package com.blainemiller.snapeye

import androidx.test.platform.app.InstrumentationRegistry
import com.blainemiller.snapeye.camera.LinkPhase
import com.blainemiller.snapeye.camera.PhoneLink
import com.blainemiller.snapeye.code.Description
import com.blainemiller.snapeye.code.SnapCode
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.webrtc.DefaultVideoDecoderFactory
import org.webrtc.DefaultVideoEncoderFactory
import org.webrtc.EglBase
import org.webrtc.MediaConstraints
import org.webrtc.PeerConnection
import org.webrtc.PeerConnectionFactory
import org.webrtc.RtpTransceiver
import org.webrtc.SdpObserver
import org.webrtc.SessionDescription
import org.webrtc.VideoFrame
import org.webrtc.VideoTrack

/**
 * The real WebRTC stack, end to end in one process: a "computer" (what docs/app/phone.js does in a
 * browser) makes an offer code exactly as the browser client does, the app answers it, the answer code
 * goes back, and video frames arrive. Runs on the emulator in CI.
 */
class PhoneLinkInteropTest {
    private val context = InstrumentationRegistry.getInstrumentation().targetContext

    private class Sdp(val onOk: (SessionDescription?) -> Unit = {}) : SdpObserver {
        val done = CountDownLatch(1)
        var result: SessionDescription? = null
        override fun onCreateSuccess(d: SessionDescription?) { result = d; done.countDown() }
        override fun onSetSuccess() { done.countDown() }
        override fun onCreateFailure(e: String?) = throw AssertionError(e)
        override fun onSetFailure(e: String?) = throw AssertionError(e)
    }

    @Test fun phoneAnswersTheComputersCodeAndVideoArrives() {
        PeerConnectionFactory.initialize(PeerConnectionFactory.InitializationOptions.builder(context).createInitializationOptions())
        val egl = EglBase.create()
        val host = PeerConnectionFactory.builder()
            .setVideoEncoderFactory(DefaultVideoEncoderFactory(egl.eglBaseContext, true, true))
            .setVideoDecoderFactory(DefaultVideoDecoderFactory(egl.eglBaseContext))
            .createPeerConnectionFactory()
        val frames = AtomicInteger()
        val connected = CountDownLatch(1)
        val gathered = CountDownLatch(1)
        val pc = host.createPeerConnection(PeerConnection.RTCConfiguration(emptyList()), object : PeerConnection.Observer {
            override fun onConnectionChange(s: PeerConnection.PeerConnectionState) { if (s == PeerConnection.PeerConnectionState.CONNECTED) connected.countDown() }
            override fun onIceGatheringChange(s: PeerConnection.IceGatheringState) { if (s == PeerConnection.IceGatheringState.COMPLETE) gathered.countDown() }
            override fun onTrack(t: org.webrtc.RtpTransceiver) { (t.receiver.track() as? VideoTrack)?.addSink { _: VideoFrame -> frames.incrementAndGet() } }
            override fun onSignalingChange(p0: PeerConnection.SignalingState?) = Unit
            override fun onIceConnectionChange(p0: PeerConnection.IceConnectionState?) = Unit
            override fun onIceConnectionReceivingChange(p0: Boolean) = Unit
            override fun onIceCandidate(p0: org.webrtc.IceCandidate?) = Unit
            override fun onIceCandidatesRemoved(p0: Array<out org.webrtc.IceCandidate>?) = Unit
            override fun onAddStream(p0: org.webrtc.MediaStream?) = Unit
            override fun onRemoveStream(p0: org.webrtc.MediaStream?) = Unit
            override fun onDataChannel(p0: org.webrtc.DataChannel?) = Unit
            override fun onRenegotiationNeeded() = Unit
            override fun onAddTrack(p0: org.webrtc.RtpReceiver?, p1: Array<out org.webrtc.MediaStream>?) = Unit
        })!!
        pc.addTransceiver(org.webrtc.MediaStreamTrack.MediaType.MEDIA_TYPE_VIDEO, RtpTransceiver.RtpTransceiverInit(RtpTransceiver.RtpTransceiverDirection.RECV_ONLY))
        val offer = Sdp().also { pc.createOffer(it, MediaConstraints()) }.apply { assertTrue(done.await(10, TimeUnit.SECONDS)) }.result!!
        Sdp().also { pc.setLocalDescription(it, offer) }.done.await(10, TimeUnit.SECONDS)
        assertTrue("host found its addresses", gathered.await(10, TimeUnit.SECONDS))
        val offerCode = SnapCode.encode(Description("offer", pc.localDescription.description))

        val scope = CoroutineScope(Dispatchers.Default)
        val link = PhoneLink(context, scope, capturerFor = { FakeCamera() }, withAudio = false)
        try {
            link.start()
            val answerCode = runBlocking { link.answer(offerCode) }
            val answer = SnapCode.decode(answerCode)
            assertEquals("answer", answer.type)
            Sdp().also { pc.setRemoteDescription(it, SessionDescription(SessionDescription.Type.ANSWER, answer.sdp)) }.done.await(10, TimeUnit.SECONDS)

            assertTrue("connected", connected.await(30, TimeUnit.SECONDS))
            val end = System.currentTimeMillis() + 15_000
            while (frames.get() < 10 && System.currentTimeMillis() < end) Thread.sleep(100)
            assertTrue("frames arrived: ${frames.get()}", frames.get() >= 10)
            assertEquals(LinkPhase.Streaming, link.phase.value)
        } finally {
            link.close(); pc.close(); host.dispose(); egl.release()
        }
    }
}
