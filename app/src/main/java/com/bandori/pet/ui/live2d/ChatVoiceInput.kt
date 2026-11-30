package com.bandori.pet.ui.live2d

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Bundle
import android.speech.RecognitionListener
import android.speech.RecognizerIntent
import android.speech.SpeechRecognizer
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.Crossfade
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Mic
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import com.bandori.pet.I18n
import java.util.Locale

@Composable
internal fun ChatVoiceInputButton(enabled: Boolean, onTranscript: (String) -> Unit) {
    val context = LocalContext.current.applicationContext
    val focusManager = LocalFocusManager.current
    val currentOnTranscript by rememberUpdatedState(onTranscript)
    val voiceInput = remember(context) { VoiceInput(context) { currentOnTranscript(it) } }
    var requestingPermission by remember { mutableStateOf(false) }
    val permission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (requestingPermission && enabled) {
            if (granted) voiceInput.start() else voiceInput.showError("chat_voice_permission")
        }
        requestingPermission = false
    }

    DisposableEffect(voiceInput) {
        onDispose { voiceInput.cancel() }
    }
    LifecycleEventEffect(Lifecycle.Event.ON_PAUSE) { voiceInput.cancel() }
    LifecycleEventEffect(Lifecycle.Event.ON_STOP) { requestingPermission = false }
    LaunchedEffect(enabled) {
        if (!enabled) {
            requestingPermission = false
            voiceInput.cancel()
        }
    }

    IconButton(
        enabled = enabled && !requestingPermission,
        onClick = {
            focusManager.clearFocus()
            when {
                !SpeechRecognizer.isRecognitionAvailable(context) -> voiceInput.showError("chat_voice_unavailable")

                ContextCompat.checkSelfPermission(context, Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED -> {
                    voiceInput.start()
                }

                else -> {
                    requestingPermission = true
                    permission.launch(Manifest.permission.RECORD_AUDIO)
                }
            }
        },
    ) {
        Icon(Icons.Outlined.Mic, contentDescription = I18n.t("chat_voice_input"))
    }

    if (voiceInput.phase != null || voiceInput.errorKey != null) {
        VoiceInputDialog(voiceInput)
    }
}

@Composable
private fun VoiceInputDialog(voiceInput: VoiceInput) {
    val phase = voiceInput.phase
    val error = voiceInput.errorKey
    AlertDialog(
        onDismissRequest = voiceInput::cancel,
        icon = {
            Surface(
                shape = CircleShape,
                color = MaterialTheme.colorScheme.secondaryContainer,
                contentColor = MaterialTheme.colorScheme.onSecondaryContainer,
            ) {
                Crossfade(targetState = phase, label = "voiceInputIndicator") { currentPhase ->
                    Box(Modifier.size(56.dp), contentAlignment = Alignment.Center) {
                        when (currentPhase) {
                            VoiceInputPhase.Listening -> VoiceWaveform(voiceInput.level)

                            VoiceInputPhase.Preparing, VoiceInputPhase.Processing -> CircularProgressIndicator(
                                modifier = Modifier.size(24.dp),
                                strokeWidth = 2.dp,
                            )

                            null -> Icon(Icons.Outlined.Mic, contentDescription = null)
                        }
                    }
                }
            }
        },
        title = { Text(I18n.t("chat_voice_input")) },
        text = {
            Column(
                modifier = Modifier.verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Crossfade(
                    targetState = error ?: phase?.statusKey.orEmpty(),
                    modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite },
                    label = "voiceInputStatus",
                ) { statusKey ->
                    Text(I18n.t(statusKey))
                }
                if (voiceInput.partialText.isNotEmpty()) {
                    Text(
                        text = voiceInput.partialText,
                        style = MaterialTheme.typography.bodyLarge,
                        color = MaterialTheme.colorScheme.onSurface,
                    )
                }
            }
        },
        confirmButton = {
            TextButton(
                enabled = error != null || phase == VoiceInputPhase.Listening,
                onClick = { if (error != null) voiceInput.cancel() else voiceInput.finish() },
            ) {
                Text(I18n.t(if (error != null) "confirm" else "chat_voice_finish"))
            }
        },
        dismissButton = {
            if (error == null) {
                TextButton(onClick = voiceInput::cancel) { Text(I18n.t("cancel")) }
            }
        },
    )
}

@Composable
private fun VoiceWaveform(amplitude: Float) {
    val level by animateFloatAsState(amplitude, tween(durationMillis = 120), label = "voiceInputLevel")
    val color = MaterialTheme.colorScheme.onSecondaryContainer
    Canvas(Modifier.size(width = 32.dp, height = 24.dp)) {
        val barWidth = 3.dp.toPx()
        val barSpacing = 6.dp.toPx()
        for (index in -2..2) {
            val barHeight = 4.dp.toPx() + level * (size.height - 4.dp.toPx()) * (1f - kotlin.math.abs(index) * 0.25f)
            drawRoundRect(
                color = color,
                topLeft = Offset(center.x + index * barSpacing - barWidth / 2, center.y - barHeight / 2),
                size = Size(barWidth, barHeight),
                cornerRadius = CornerRadius(barWidth / 2),
            )
        }
    }
}

private enum class VoiceInputPhase(val statusKey: String) {
    Preparing("chat_voice_preparing"),
    Listening("chat_voice_listening"),
    Processing("chat_voice_processing"),
}

private class VoiceInput(private val context: Context, private val onTranscript: (String) -> Unit) {
    private var recognizer: SpeechRecognizer? = null
    var phase by mutableStateOf<VoiceInputPhase?>(null)
        private set
    var errorKey by mutableStateOf<String?>(null)
        private set
    var partialText by mutableStateOf("")
        private set
    var level by mutableFloatStateOf(0f)
        private set

    fun start() {
        if (recognizer != null) return
        errorKey = null
        phase = VoiceInputPhase.Preparing
        try {
            val session = SpeechRecognizer.createSpeechRecognizer(context)
            recognizer = session
            session.setRecognitionListener(listener(session))
            session.startListening(
                Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH)
                    .putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
                    .putExtra(RecognizerIntent.EXTRA_LANGUAGE, Locale.getDefault().toLanguageTag())
                    .putExtra(RecognizerIntent.EXTRA_PARTIAL_RESULTS, true)
                    .putExtra(RecognizerIntent.EXTRA_MAX_RESULTS, 1),
            )
        } catch (_: SecurityException) {
            showError("chat_voice_permission")
        }
    }

    fun finish() {
        if (phase != VoiceInputPhase.Listening) return
        phase = VoiceInputPhase.Processing
        recognizer?.stopListening()
    }

    fun cancel() {
        reset()
        errorKey = null
    }

    fun showError(key: String) {
        reset()
        errorKey = key
    }

    private fun reset() {
        val session = recognizer
        recognizer = null
        // Ignore callbacks from the previous session after canceling or switching conversations.
        session?.destroy()
        phase = null
        partialText = ""
        level = 0f
    }

    private fun listener(session: SpeechRecognizer) = object : RecognitionListener {
        override fun onReadyForSpeech(params: Bundle?) {
            if (recognizer === session && phase == VoiceInputPhase.Preparing) phase = VoiceInputPhase.Listening
        }

        override fun onBeginningOfSpeech() = Unit

        override fun onRmsChanged(rmsdB: Float) {
            if (recognizer === session && rmsdB.isFinite()) level = (rmsdB / 12f).coerceIn(0f, 1f)
        }

        override fun onBufferReceived(buffer: ByteArray?) = Unit

        override fun onEndOfSpeech() {
            if (recognizer === session) phase = VoiceInputPhase.Processing
        }

        override fun onError(error: Int) {
            if (recognizer !== session) return
            showError(
                when (error) {
                    SpeechRecognizer.ERROR_INSUFFICIENT_PERMISSIONS -> "chat_voice_permission"
                    SpeechRecognizer.ERROR_NO_MATCH, SpeechRecognizer.ERROR_SPEECH_TIMEOUT -> "chat_voice_no_speech"
                    SpeechRecognizer.ERROR_NETWORK, SpeechRecognizer.ERROR_NETWORK_TIMEOUT -> "chat_voice_network"
                    SpeechRecognizer.ERROR_LANGUAGE_NOT_SUPPORTED, SpeechRecognizer.ERROR_LANGUAGE_UNAVAILABLE -> "chat_voice_language"
                    else -> "chat_voice_failed"
                },
            )
        }

        override fun onResults(results: Bundle?) {
            if (recognizer !== session) return
            val transcript = bestTranscript(results)
            if (transcript.isEmpty()) {
                showError("chat_voice_no_speech")
            } else {
                reset()
                onTranscript(transcript)
            }
        }

        override fun onPartialResults(partialResults: Bundle?) {
            if (recognizer !== session) return
            val transcript = bestTranscript(partialResults)
            if (transcript.isNotEmpty()) partialText = transcript
        }

        override fun onEvent(eventType: Int, params: Bundle?) = Unit
    }

    private fun bestTranscript(results: Bundle?): String = results
        ?.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)
        ?.firstOrNull { it.isNotBlank() }
        ?.trim()
        .orEmpty()
}
