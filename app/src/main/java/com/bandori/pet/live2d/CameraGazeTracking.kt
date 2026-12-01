package com.bandori.pet.live2d

import android.graphics.PixelFormat
import android.util.Log
import android.util.Size
import android.view.Surface
import android.view.View
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.core.content.ContextCompat
import androidx.lifecycle.LifecycleOwner
import com.google.mediapipe.framework.image.BitmapImageBuilder
import com.google.mediapipe.framework.image.ByteBufferImageBuilder
import com.google.mediapipe.framework.image.MPImage
import com.google.mediapipe.tasks.core.BaseOptions
import com.google.mediapipe.tasks.vision.core.RunningMode
import com.google.mediapipe.tasks.vision.facelandmarker.FaceLandmarker
import java.io.Closeable
import java.util.concurrent.Executors

internal class CameraGazeTracking(
    private val view: View,
    private val lifecycleOwner: LifecycleOwner,
    private val onPose: (CameraFacePose) -> Unit,
    private val onError: () -> Unit,
) : Closeable {
    private val context = view.context.applicationContext
    private val mainExecutor = ContextCompat.getMainExecutor(context)
    private val analyzerExecutor = Executors.newSingleThreadExecutor()
    private val analysis = ImageAnalysis.Builder()
        .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
        .setOutputImageFormat(ImageAnalysis.OUTPUT_IMAGE_FORMAT_RGBA_8888)
        .setOutputImageRotationEnabled(true)
        .setTargetRotation(view.display?.rotation ?: Surface.ROTATION_0)
        .setResolutionSelector(
            ResolutionSelector.Builder()
                .setResolutionStrategy(ResolutionStrategy(Size(640, 480), ResolutionStrategy.FALLBACK_RULE_CLOSEST_LOWER_THEN_HIGHER))
                .build(),
        )
        .build()
    private var provider: ProcessCameraProvider? = null

    @Volatile
    private var closed = false

    // Access both only on the analyzer executor, including when closing the detector.
    private var landmarker: FaceLandmarker? = null
    private var nextFrameMillis = 0L
    private var nextDiagnosticMillis = 0L

    fun start() {
        val future = ProcessCameraProvider.getInstance(context)
        future.addListener(
            {
                if (!closed) {
                    runCatching {
                        val cameraProvider = future.get()
                        provider = cameraProvider
                        analysis.setAnalyzer(analyzerExecutor, ::analyze)
                        cameraProvider.bindToLifecycle(lifecycleOwner, CameraSelector.DEFAULT_FRONT_CAMERA, analysis)
                    }.onFailure(::fail)
                }
            },
            mainExecutor,
        )
    }

    private fun analyze(image: ImageProxy) {
        val pose = runCatching {
            image.use {
                val timestampMillis = image.imageInfo.timestamp / 1_000_000
                if (closed || timestampMillis < nextFrameMillis) return
                nextFrameMillis = timestampMillis + 66

                val firstFrame = landmarker == null
                val detector = landmarker ?: createLandmarker().also { landmarker = it }
                image.toTrackingFrame().use { frame ->
                    val result = detector.detectForVideo(frame, timestampMillis)
                    if (firstFrame) Log.d("CameraGazeTracking", "Processed first front camera frame")
                    val landmarks = result.faceLandmarks().firstOrNull()
                    val matrix = result.facialTransformationMatrixes().orElse(emptyList()).firstOrNull()
                    val head = matrix?.let { HeadAngles.fromFaceMatrix(it) }
                    val eyes = landmarks?.let { GazeDirection.fromLandmarks(it, frame.width.toFloat() / frame.height) }
                    if (Log.isLoggable("CameraGazeTracking", Log.VERBOSE) && timestampMillis >= nextDiagnosticMillis) {
                        nextDiagnosticMillis = timestampMillis + 500
                        Log.v("CameraGazeTracking", "Face landmarks=${landmarks?.size ?: 0}, head=$head, eyes=$eyes")
                    }
                    if (head != null || eyes != null) CameraFacePose(head, eyes) else null
                }
            }
        }.getOrElse {
            mainExecutor.execute { fail(it) }
            return
        }

        mainExecutor.execute {
            if (closed) return@execute
            val rotation = view.display?.rotation ?: Surface.ROTATION_0
            if (analysis.targetRotation != rotation) {
                analysis.targetRotation = rotation
            } else if (pose != null) {
                onPose(pose)
            }
        }
    }

    private fun ImageProxy.toTrackingFrame(): MPImage {
        val plane = planes.firstOrNull()
        val rowBytes = width * 4
        val byteCount = rowBytes * height
        if (format == PixelFormat.RGBA_8888 && plane != null && plane.pixelStride == 4 && plane.rowStride == rowBytes) {
            val buffer = plane.buffer
            if (buffer.isDirect && buffer.position() == 0 && buffer.capacity() == byteCount && buffer.limit() == byteCount) {
                // Detection is synchronous and image.use keeps the camera plane alive.
                return ByteBufferImageBuilder(buffer, width, height, MPImage.IMAGE_FORMAT_RGBA).build()
            }
        }
        return BitmapImageBuilder(toBitmap()).build()
    }

    private fun createLandmarker(): FaceLandmarker = FaceLandmarker.createFromOptions(
        context,
        FaceLandmarker.FaceLandmarkerOptions.builder()
            .setBaseOptions(BaseOptions.builder().setModelAssetPath("face_landmarker/face_landmarker.task").build())
            .setRunningMode(RunningMode.VIDEO)
            .setNumFaces(1)
            .setOutputFacialTransformationMatrixes(true)
            .build(),
    )

    private fun fail(error: Throwable) {
        if (closed) return
        Log.w("CameraGazeTracking", "Eye tracking failed", error)
        close()
        onError()
    }

    override fun close() {
        if (closed) return
        closed = true
        analysis.clearAnalyzer()
        provider?.unbind(analysis)
        analyzerExecutor.execute { landmarker?.close() }
        analyzerExecutor.shutdown()
    }
}
