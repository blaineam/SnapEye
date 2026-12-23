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

    // What the camera screen shows lives here, with the camera, so turning the phone (which makes the screen
    // anew) or visiting another tab loses nothing: the code still to be carried to the computer, above all.
    private val _front = MutableStateFlow(false)
    /** Whether the camera in use faces the person (the screen mirrors only its own preview of it). */
    val isFront: StateFlow<Boolean> = _front
    private val _previewOnly = MutableStateFlow(false)
    /** "Try it on this phone": the picture stays on the phone. False once a code for a computer is made. */
    val previewOnly: StateFlow<Boolean> = _previewOnly
    private val _offer = MutableStateFlow("")
    /** The link from the computer, as typed, pasted or scanned. */
    val offer: StateFlow<String> = _offer
    private val _code = MutableStateFlow<String?>(null)
    /** The answer code to hand back to the computer, once made. */
    val code: StateFlow<String?> = _code
    private val _error = MutableStateFlow<String?>(null)
    val error: StateFlow<String?> = _error
    private val _making = MutableStateFlow(false)
    /** A code is being made (gathering the network's addresses takes up to 3 s). */
    val making: StateFlow<Boolean> = _making
    private val _connectOpen = MutableStateFlow(true)
    /** Whether the connect panel is out. In try mode it stays in until asked for. */
    val connectOpen: StateFlow<Boolean> = _connectOpen

    fun setOffer(text: String) { _offer.value = text }
    fun openConnect() { _connectOpen.value = true }

    /** Makes the answer code for [text] in the camera's own scope, so a turn of the phone does not cut it off. */
    fun makeCode(text: String) {
        if (_making.value || text.isBlank()) return
        _offer.value = text
        _error.value = null
        _making.value = true
        scope.launch {
            try {
                _code.value = answer(text)
                _previewOnly.value = false
            } catch (e: SnapCodeException) {
                _error.value = e.message
            } catch (e: IllegalStateException) {
                _error.value = e.message
            } finally {
                _making.value = false
            }
        }
    }

    /** The computer is gone for good: its code cannot be used again, so the screen asks for a new link. */
    private fun failed() {
        _phase.value = LinkPhase.Failed
        _code.value = null
        _connectOpen.value = true
        _error.value = Say.t(R.string.phase_failed)
    }

    /** Opens the camera and microphone. Needs the CAMERA and RECORD_AUDIO permissions already granted. */
    fun start(frontFacing: Boolean = false, previewOnly: Boolean = false) {
        if (_phase.value != LinkPhase.Idle) return
        _phase.value = LinkPhase.Starting
        front = frontFacing
        _front.value = frontFacing
        _previewOnly.value = previewOnly
        _connectOpen.value = !previewOnly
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
            override fun onCameraSwitchDone(isFrontCamera: Boolean) { front = isFrontCamera; upright?.front = isFrontCamera; _front.value = isFrontCamera }
            override fun onCameraSwitchError(errorDescription: String?) = Unit
        })
    }

    /** Every lens this phone has (front, back, ultra-wide, telephoto), judged from what the camera system reports about each camera. */
    fun lenses(): List<LensOption> {
        val manager = context.getSystemService(android.hardware.camera2.CameraManager::class.java) ?: return emptyList()
        val e = Camera2Enumerator(context)
        val facts = e.deviceNames.mapNotNull { n ->
            val ch = runCatching { manager.getCameraCharacteristics(n) }.getOrNull() ?: return@mapNotNull null
            val focal = ch.get(android.hardware.camera2.CameraCharacteristics.LENS_INFO_AVAILABLE_FOCAL_LENGTHS)?.firstOrNull()
            val sensor = ch.get(android.hardware.camera2.CameraCharacteristics.SENSOR_INFO_PHYSICAL_SIZE)?.width
            CameraFacts(n, e.isFrontFacing(n), focal, sensor)
        }
        return Lenses.choices(facts)
    }

    /** Sends this lens from now on: only the capture changes, the connection to the computer stays. */
    fun useLens(name: String) {
        (capturer as? CameraVideoCapturer)?.switchCamera(object : CameraVideoCapturer.CameraSwitchHandler {
            override fun onCameraSwitchDone(isFrontCamera: Boolean) { front = isFrontCamera; upright?.front = isFrontCamera; _front.value = isFrontCamera; _lens.value = name }
            override fun onCameraSwitchError(errorDescription: String?) = Unit
        }, name)
    }

    private val _lens = MutableStateFlow<String?>(null)
    /** The camera library's name for the lens in use, once chosen by name (null until then). */
    val lens: StateFlow<String?> = _lens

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
        val connection = f.createPeerConnection(PeerConnection.RTCConfiguration(servers), Observer(++generation))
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


    /** Counts the connections made, so a replaced one's last words (it fails as it closes) are not taken as news. */
    @Volatile private var generation = 0

    private inner class Observer(private val made: Int) : PeerConnection.Observer {
        override fun onConnectionChange(newState: PeerConnection.PeerConnectionState) {
            if (made != generation) return
            when (newState) {
                PeerConnection.PeerConnectionState.CONNECTED -> { lostJob?.cancel(); _phase.value = LinkPhase.Streaming }
                // A dropped Wi-Fi often comes back by itself: give it a moment before calling it lost.
                PeerConnection.PeerConnectionState.DISCONNECTED -> {
                    _phase.value = LinkPhase.Lost
                    lostJob?.cancel()
                    lostJob = scope.launch { delay(LOST_GRACE_MS); if (_phase.value == LinkPhase.Lost) failed() }
                }
                PeerConnection.PeerConnectionState.FAILED -> scope.launch { failed() }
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
