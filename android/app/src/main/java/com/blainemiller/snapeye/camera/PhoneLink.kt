package com.blainemiller.snapeye.camera

import com.blainemiller.snapeye.R
import com.blainemiller.snapeye.Say
import android.content.Context
import com.blainemiller.snapeye.audio.AudioInputs
import com.blainemiller.snapeye.audio.Level
import com.blainemiller.snapeye.code.Description
import com.blainemiller.snapeye.code.SnapCode
import com.blainemiller.snapeye.code.SnapCodeException
import kotlin.coroutines.resume
import kotlin.coroutines.resumeWithException
import kotlinx.coroutines.CancellableContinuation
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withTimeoutOrNull
import org.webrtc.AudioSource
import org.webrtc.AudioTrack
import org.webrtc.Camera2Enumerator
import org.webrtc.CameraVideoCapturer
import org.webrtc.DataChannel
import org.webrtc.DefaultVideoDecoderFactory
import org.webrtc.DefaultVideoEncoderFactory
import org.webrtc.EglBase
import org.webrtc.IceCandidate
import org.webrtc.MediaConstraints
import org.webrtc.MediaStream
import org.webrtc.PeerConnection
import org.webrtc.PeerConnectionFactory
import org.webrtc.RtpReceiver
import org.webrtc.RtpTransceiver
import org.webrtc.SdpObserver
import org.webrtc.SessionDescription
import org.webrtc.SurfaceTextureHelper
import org.webrtc.VideoCapturer
import org.webrtc.VideoSource
import org.webrtc.VideoTrack
import org.webrtc.audio.JavaAudioDeviceModule

enum class LinkPhase { Idle, Starting, Ready, Connecting, Streaming, Lost, Failed }

/**
 * A phone as a camera and microphone for SnapEye, over WebRTC with no server: the computer's link
 * carries an offer, this answers, and the answer is passed back as a short code (`SnapCode`).
 * Mirrors `answerOffer` in docs/app/phone.js.
 */
class PhoneLink(
    private val context: Context,
    private val scope: CoroutineScope,
    /** Where the pictures come from; tests pass a generated source, the app passes the real camera. */
    private val capturerFor: (front: Boolean) -> VideoCapturer? = { front -> defaultCapturer(context, front) },
    private val withAudio: Boolean = true,
) {
    private val _phase = MutableStateFlow(LinkPhase.Idle)
    val phase: StateFlow<LinkPhase> = _phase
    val eglBase: EglBase = EglBase.create()

    private val _level = MutableStateFlow(0f)
    /** The real level of the microphone's samples, 0 to 1, for the meter. */
    val level: StateFlow<Float> = _level

    private var factory: PeerConnectionFactory? = null
    private var audioModule: JavaAudioDeviceModule? = null
    private var upright: UprightObserver? = null
    private var capturer: VideoCapturer? = null
    private var helper: SurfaceTextureHelper? = null
    private var videoSource: VideoSource? = null
    private var audioSource: AudioSource? = null
    var videoTrack: VideoTrack? = null; private set
    private var audioTrack: AudioTrack? = null
    private var pc: PeerConnection? = null
    private var front = false
    private var lostJob: Job? = null

    /** Opens the camera and microphone. Needs the CAMERA and RECORD_AUDIO permissions already granted. */
    fun start(frontFacing: Boolean = false) {
        if (_phase.value != LinkPhase.Idle) return
        _phase.value = LinkPhase.Starting
        front = frontFacing
        PeerConnectionFactory.initialize(PeerConnectionFactory.InitializationOptions.builder(context.applicationContext).createInitializationOptions())
        // The audio module is ours so the meter reads the samples and the person's choice of microphone applies.
        val adm = if (withAudio) JavaAudioDeviceModule.builder(context.applicationContext)
            .setSamplesReadyCallback { s -> _level.value = Level.fall(_level.value, Level.ofPcm16(s.data)) }
            .createAudioDeviceModule().also { audioModule = it; it.setPreferredInputDevice(AudioInputs.chosen(context)) } else null
        val f = PeerConnectionFactory.builder()
            .apply { adm?.let { setAudioDeviceModule(it) } }
            .setVideoEncoderFactory(DefaultVideoEncoderFactory(eglBase.eglBaseContext, true, true))
            .setVideoDecoderFactory(DefaultVideoDecoderFactory(eglBase.eglBaseContext))
            .createPeerConnectionFactory()
        factory = f
        val cap = capturerFor(front) ?: run { _phase.value = LinkPhase.Failed; return }
        capturer = cap
        helper = SurfaceTextureHelper.create("snapeye-capture", eglBase.eglBaseContext)
        videoSource = f.createVideoSource(cap.isScreencast).also {
            // The picture is turned by how the phone is really held, not by what the screen does.
            val u = UprightObserver(it.capturerObserver, context).also { u -> u.front = front; upright = u }
            cap.initialize(helper, context.applicationContext, u)
        }
        cap.startCapture(1920, 1080, 30)
        videoTrack = f.createVideoTrack("snapeye-video", videoSource)
        if (withAudio) {
            // Like the browser page: no processing, the computer mixes the sound itself.
            val c = MediaConstraints().apply {
                for (k in listOf("googEchoCancellation", "googAutoGainControl", "googNoiseSuppression", "googHighpassFilter"))
                    mandatory.add(MediaConstraints.KeyValuePair(k, "false"))
            }
            audioSource = f.createAudioSource(c)
            audioTrack = f.createAudioTrack("snapeye-audio", audioSource)
        }
        _phase.value = LinkPhase.Ready
    }

    fun switchCamera() {
        (capturer as? CameraVideoCapturer)?.switchCamera(object : CameraVideoCapturer.CameraSwitchHandler {
            override fun onCameraSwitchDone(isFrontCamera: Boolean) { front = isFrontCamera; upright?.front = isFrontCamera }
            override fun onCameraSwitchError(errorDescription: String?) = Unit
        })
    }

    /** Records from this microphone from now on (null: the phone chooses). */
    fun useInput(device: android.media.AudioDeviceInfo?) { audioModule?.setPreferredInputDevice(device) }

    /** Takes the computer's code and returns the answer code to hand back. */
    suspend fun answer(offerCode: String): String {
        val f = checkNotNull(factory) { Say.t(R.string.err_start_camera_first) }
        val offer = SnapCode.decode(SnapCode.fromLink(offerCode))
        if (offer.type != "offer") throw SnapCodeException(Say.t(R.string.err_not_connection_link))
        _phase.value = LinkPhase.Connecting
        pc?.close()
        val servers = if (offer.sdp.contains("srflx")) listOf(PeerConnection.IceServer.builder("stun:stun.l.google.com:19302").createIceServer()) else emptyList()
        val connection = f.createPeerConnection(PeerConnection.RTCConfiguration(servers), Observer())
            ?: throw SnapCodeException(Say.t(R.string.err_phone_no_connection))
        pc = connection
        connection.setRemote(SessionDescription(SessionDescription.Type.OFFER, offer.sdp))
        for (t in connection.transceivers) {
            val track = when (t.mediaType) {
                org.webrtc.MediaStreamTrack.MediaType.MEDIA_TYPE_VIDEO -> videoTrack
                org.webrtc.MediaStreamTrack.MediaType.MEDIA_TYPE_AUDIO -> audioTrack
                else -> null
            } ?: continue
            t.sender.setTrack(track, false)
            t.direction = RtpTransceiver.RtpTransceiverDirection.SEND_ONLY
        }
        val answer = connection.createAnswerSuspend()
        connection.setLocal(answer)
        withTimeoutOrNull(3000) { while (connection.iceGatheringState() != PeerConnection.IceGatheringState.COMPLETE) delay(50) }
        val local = connection.localDescription ?: answer
        return SnapCode.encode(Description("answer", local.description))
    }

    fun close() {
        lostJob?.cancel()
        pc?.close(); pc = null
        runCatching { capturer?.stopCapture() }
        upright?.stop(); upright = null
        capturer?.dispose(); capturer = null
        videoTrack?.dispose(); videoTrack = null
        audioTrack?.dispose(); audioTrack = null
        videoSource?.dispose(); videoSource = null
        audioSource?.dispose(); audioSource = null
        helper?.dispose(); helper = null
        factory?.dispose(); factory = null
        audioModule?.release(); audioModule = null
        _level.value = 0f
        eglBase.release()
        _phase.value = LinkPhase.Idle
    }


    private inner class Observer : PeerConnection.Observer {
        override fun onConnectionChange(newState: PeerConnection.PeerConnectionState) {
            when (newState) {
                PeerConnection.PeerConnectionState.CONNECTED -> { lostJob?.cancel(); _phase.value = LinkPhase.Streaming }
                // A dropped Wi-Fi often comes back by itself: give it a moment before calling it lost.
                PeerConnection.PeerConnectionState.DISCONNECTED -> {
                    _phase.value = LinkPhase.Lost
                    lostJob?.cancel()
                    lostJob = scope.launch { delay(LOST_GRACE_MS); if (_phase.value == LinkPhase.Lost) _phase.value = LinkPhase.Failed }
                }
                PeerConnection.PeerConnectionState.FAILED -> _phase.value = LinkPhase.Failed
                else -> Unit
            }
        }
        override fun onSignalingChange(p0: PeerConnection.SignalingState?) = Unit
        override fun onIceConnectionChange(p0: PeerConnection.IceConnectionState?) = Unit
        override fun onIceConnectionReceivingChange(p0: Boolean) = Unit
        override fun onIceGatheringChange(p0: PeerConnection.IceGatheringState?) = Unit
        override fun onIceCandidate(p0: IceCandidate?) = Unit
        override fun onIceCandidatesRemoved(p0: Array<out IceCandidate>?) = Unit
        override fun onAddStream(p0: MediaStream?) = Unit
        override fun onRemoveStream(p0: MediaStream?) = Unit
        override fun onDataChannel(p0: DataChannel?) = Unit
        override fun onRenegotiationNeeded() = Unit
        override fun onAddTrack(p0: RtpReceiver?, p1: Array<out MediaStream>?) = Unit
    }

    companion object {
        const val LOST_GRACE_MS = 8000L

        fun defaultCapturer(context: Context, front: Boolean): VideoCapturer? {
            val e = Camera2Enumerator(context)
            val name = e.deviceNames.firstOrNull { e.isFrontFacing(it) == front }
                ?: e.deviceNames.firstOrNull() ?: return null
            return e.createCapturer(name, null)
        }
    }
}

private class Done(private val cont: CancellableContinuation<SessionDescription?>, private val sdp: SessionDescription?) : SdpObserver {
    override fun onCreateSuccess(d: SessionDescription?) { if (cont.isActive) cont.resume(d) }
    override fun onSetSuccess() { if (cont.isActive) cont.resume(sdp) }
    override fun onCreateFailure(e: String?) { if (cont.isActive) cont.resumeWithException(SnapCodeException(Say.t(R.string.err_connection_failed_why, e ?: ""))) }
    override fun onSetFailure(e: String?) { if (cont.isActive) cont.resumeWithException(SnapCodeException(Say.t(R.string.err_connection_failed_why, e ?: ""))) }
}

private suspend fun PeerConnection.setRemote(d: SessionDescription) {
    suspendCancellableCoroutine<SessionDescription?> { setRemoteDescription(Done(it, d), d) }
}
private suspend fun PeerConnection.setLocal(d: SessionDescription) {
    suspendCancellableCoroutine<SessionDescription?> { setLocalDescription(Done(it, d), d) }
}
private suspend fun PeerConnection.createAnswerSuspend(): SessionDescription =
    suspendCancellableCoroutine<SessionDescription?> { createAnswer(Done(it, null), MediaConstraints()) }
        ?: throw SnapCodeException(Say.t(R.string.err_connection_failed))
