package com.blainemiller.snapeye

import android.content.Context
import com.blainemiller.snapeye.code.Description
import com.blainemiller.snapeye.code.SnapCode
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import org.webrtc.DefaultVideoDecoderFactory
import org.webrtc.DefaultVideoEncoderFactory
import org.webrtc.EglBase
import org.webrtc.MediaConstraints
import org.webrtc.PeerConnection
import org.webrtc.PeerConnectionFactory
import org.webrtc.RtpTransceiver
import org.webrtc.SdpObserver
import org.webrtc.SessionDescription

/** The other end of the phone camera, as the browser client does it, so the app can really be connected. */
class FakeComputer(context: Context) : AutoCloseable {
    private class Sdp : SdpObserver {
        val done = CountDownLatch(1)
        var result: SessionDescription? = null
        override fun onCreateSuccess(d: SessionDescription?) { result = d; done.countDown() }
        override fun onSetSuccess() { done.countDown() }
        override fun onCreateFailure(e: String?) = throw AssertionError(e)
        override fun onSetFailure(e: String?) = throw AssertionError(e)
    }

    private val egl: EglBase
    private val factory: PeerConnectionFactory
    private val gathered = CountDownLatch(1)
    private val pc: PeerConnection

    init {
        PeerConnectionFactory.initialize(PeerConnectionFactory.InitializationOptions.builder(context).createInitializationOptions())
        egl = EglBase.create()
        factory = PeerConnectionFactory.builder()
            .setVideoEncoderFactory(DefaultVideoEncoderFactory(egl.eglBaseContext, true, true))
            .setVideoDecoderFactory(DefaultVideoDecoderFactory(egl.eglBaseContext))
            .createPeerConnectionFactory()
        pc = factory.createPeerConnection(PeerConnection.RTCConfiguration(emptyList()), object : PeerConnection.Observer {
            override fun onIceGatheringChange(s: PeerConnection.IceGatheringState) { if (s == PeerConnection.IceGatheringState.COMPLETE) gathered.countDown() }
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
    }

    fun offerCode(): String {
        val create = Sdp().also { pc.createOffer(it, MediaConstraints()) }
        check(create.done.await(10, TimeUnit.SECONDS))
        Sdp().also { pc.setLocalDescription(it, create.result) }.done.await(10, TimeUnit.SECONDS)
        check(gathered.await(10, TimeUnit.SECONDS)) { "no addresses" }
        return SnapCode.encode(Description("offer", pc.localDescription.description))
    }

    fun accept(answerCode: String) {
        val answer = SnapCode.decode(answerCode)
        Sdp().also { pc.setRemoteDescription(it, SessionDescription(SessionDescription.Type.ANSWER, answer.sdp)) }.done.await(10, TimeUnit.SECONDS)
    }

    override fun close() {
        pc.dispose()
        factory.dispose()
        egl.release()
    }
}
