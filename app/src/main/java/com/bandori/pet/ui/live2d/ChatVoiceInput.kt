package com.bandori.pet.ui.live2d

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Bundle
import android.speech.RecognitionListener
import android.speech.RecognizerIntent
import android.speech.SpeechRecognizer
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.Mic
import androidx.compose.material.icons.outlined.Send
import androidx.compose.material.icons.outlined.Stop
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.FilledIconButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import com.bandori.pet.I18n
import java.util.Locale

private val ChatInputCornerRadius = 22.dp

@Composable
internal fun rememberChatVoiceInput(onTranscript: (String) -> Unit): ChatVoiceInput {
    val context = LocalContext.current.applicationContext
    val currentOnTranscript by rememberUpdatedState(onTranscript)
    val voiceInput = remember(context) { ChatVoiceInput(context) { currentOnTranscript(it) } }

    DisposableEffect(voiceInput) {
        onDispose { voiceInput.cancel() }
    }
    LifecycleEventEffect(Lifecycle.Event.ON_PAUSE) { voiceInput.cancel() }
    return voiceInput
}

@Composable
internal fun ChatComposer(
    draft: TextFieldValue,
    onDraftChange: (TextFieldValue) -> Unit,
    voiceInput: ChatVoiceInput?,
    compactForIme: Boolean,
    canEdit: Boolean,
    generating: Boolean,
    onSend: () -> Unit,
    onStopGeneration: () -> Unit,
) {
    val phase = voiceInput?.phase
    val voiceActive = phase != null
    val status = phase?.let { I18n.t(it.statusKey) }
    val voiceError = voiceInput?.errorKey?.let { I18n.t(it) }
    val canSendDraft = canEdit && !voiceActive && draft.text.isNotBlank()
    val displayedDraft = if (voiceActive) {
        val preview = appendVoiceTranscript(draft.text, voiceInput?.partialText.orEmpty())
        TextFieldValue(preview, selection = TextRange(preview.length))
    } else {
        draft
    }

    BackHandler(enabled = voiceActive) { voiceInput?.cancel() }
    Column(Modifier.fillMaxWidth()) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.Bottom,
        ) {
            OutlinedTextField(
                value = displayedDraft,
                onValueChange = {
                    if (voiceInput?.phase == null) {
                        if (it.text != draft.text && voiceError != null) voiceInput?.cancel()
                        onDraftChange(it)
                    }
                },
                modifier = Modifier
                    .weight(1f)
                    .voiceHalo(voiceInput)
                    .semantics { if (status != null) stateDescription = status },
                placeholder = {
                    Text(status ?: I18n.t("chat_input_hint"), maxLines = 1, overflow = TextOverflow.Ellipsis)
                },
                trailingIcon = {
                    if (voiceInput != null) {
                        key(voiceInput) {
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                if (voiceActive) {
                                    IconButton(onClick = voiceInput::cancel) {
                                        Icon(Icons.Outlined.Close, contentDescription = I18n.t("chat_voice_cancel"))
                                    }
                                }
                                ChatMicrophoneButton(voiceInput, enabled = canEdit)
                            }
                        }
                    }
                },
                maxLines = if (compactForIme) 1 else 4,
                enabled = canEdit,
                readOnly = voiceActive,
                isError = voiceError != null,
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Send),
                keyboardActions = KeyboardActions(onSend = {
                    if (canSendDraft && voiceInput?.phase == null) onSend()
                }),
                shape = RoundedCornerShape(ChatInputCornerRadius),
                colors = if (voiceActive) {
                    OutlinedTextFieldDefaults.colors(
                        unfocusedBorderColor = MaterialTheme.colorScheme.primary,
                        focusedContainerColor = MaterialTheme.colorScheme.surfaceContainerHigh,
                        unfocusedContainerColor = MaterialTheme.colorScheme.surfaceContainerHigh,
                    )
                } else {
                    OutlinedTextFieldDefaults.colors()
                },
            )
            Spacer(Modifier.width(8.dp))
            FilledIconButton(
                onClick = {
                    if (generating) {
                        onStopGeneration()
                    } else if (canSendDraft && voiceInput?.phase == null) {
                        onSend()
                    }
                },
                enabled = generating || canSendDraft,
                modifier = Modifier.size(48.dp),
            ) {
                Icon(
                    if (generating) Icons.Outlined.Stop else Icons.Outlined.Send,
                    contentDescription = I18n.t(if (generating) "chat_stop" else "chat_send"),
                )
            }
        }
        if (voiceError != null && !compactForIme) {
            Text(
                text = voiceError,
                modifier = Modifier
                    .padding(start = 16.dp, end = 16.dp, top = 4.dp)
                    .semantics { liveRegion = LiveRegionMode.Polite },
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.error,
            )
        }
    }
}

@Composable
private fun ChatMicrophoneButton(voiceInput: ChatVoiceInput, enabled: Boolean) {
    val context = LocalContext.current
    val focusManager = LocalFocusManager.current
    val keyboard = LocalSoftwareKeyboardController.current
    val phase = voiceInput.phase
    var requestingPermission by remember { mutableStateOf(false) }
    val permission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (requestingPermission && enabled) {
            if (granted) voiceInput.start() else voiceInput.showError("chat_voice_permission")
        }
        requestingPermission = false
    }

    LifecycleEventEffect(Lifecycle.Event.ON_STOP) { requestingPermission = false }
    LaunchedEffect(enabled) {
        if (!enabled) {
            requestingPermission = false
            voiceInput.cancel()
        }
    }

    IconButton(
        enabled = enabled && !requestingPermission && (phase == null || phase == VoiceInputPhase.Listening),
        onClick = {
            if (voiceInput.phase == VoiceInputPhase.Listening) {
                voiceInput.finish()
            } else if (voiceInput.phase == null) {
                focusManager.clearFocus()
                keyboard?.hide()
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
            }
        },
    ) {
        when (phase) {
            null -> Icon(Icons.Outlined.Mic, contentDescription = I18n.t("chat_voice_input"))

            VoiceInputPhase.Listening -> Icon(
                Icons.Outlined.Stop,
                contentDescription = I18n.t("chat_voice_finish"),
                tint = MaterialTheme.colorScheme.primary,
            )

            VoiceInputPhase.Preparing, VoiceInputPhase.Processing -> CircularProgressIndicator(
                modifier = Modifier.size(20.dp),
                strokeWidth = 2.dp,
            )
        }
    }
}

@Composable
private fun Modifier.voiceHalo(voiceInput: ChatVoiceInput?): Modifier {
    val phase = voiceInput?.phase
    val listening = phase == VoiceInputPhase.Listening
    val intensity by animateFloatAsState(
        targetValue = when {
            listening -> 1f
            phase != null -> 0.55f
            else -> 0f
        },
        animationSpec = tween(durationMillis = 200),
        label = "voiceHaloIntensity",
    )
    val level by animateFloatAsState(
        targetValue = if (listening) voiceInput?.level ?: 0f else 0f,
        animationSpec = tween(durationMillis = 120),
        label = "voiceHaloLevel",
    )
    val color = MaterialTheme.colorScheme.primary
    return drawBehind {
        if (intensity <= 0f) return@drawBehind
        val spread = (3f + 5f * level).dp.toPx()
        val opacity = intensity * (0.20f + 0.25f * level)
        val radius = ChatInputCornerRadius.toPx()
        for (band in 8 downTo 1) {
            val fraction = band / 8f
            val outset = spread * fraction
            drawRoundRect(
                color = color.copy(alpha = opacity * (1f - 0.94f * fraction)),
                topLeft = Offset(-outset, -outset),
                size = Size(size.width + 2 * outset, size.height + 2 * outset),
                cornerRadius = CornerRadius(radius + outset),
                style = Stroke(width = spread / 3f),
            )
        }
    }
}

internal fun appendVoiceTranscript(draft: String, transcript: String): String {
    if (transcript.isEmpty()) return draft
    val separator = if (draft.isNotEmpty() && !draft.last().isWhitespace()) " " else ""
    return draft + separator + transcript
}

internal enum class VoiceInputPhase(val statusKey: String) {
    Preparing("chat_voice_preparing"),
    Listening("chat_voice_listening"),
    Processing("chat_voice_processing"),
}

internal class ChatVoiceInput(private val context: Context, private val onTranscript: (String) -> Unit) {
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
            if (recognizer === session && rmsdB.isFinite()) level = ((rmsdB + 2f) / 12f).coerceIn(0f, 1f)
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
