package com.bandori.pet.live2d

import androidx.compose.ui.geometry.Offset
import com.google.mediapipe.tasks.components.containers.NormalizedLandmark

// Live2D eye parameters use screen-right and up as their positive directions.
internal data class GazeDirection(val x: Float, val y: Float) {
    companion object {
        fun fromLandmarks(landmarks: List<NormalizedLandmark>, aspectRatio: Float): GazeDirection? {
            if (landmarks.size <= 473) return null

            // Landmarks are normalized separately along each axis. Use the same units
            // for both before projecting onto axes that rotate with each eye.
            fun point(index: Int): Offset = landmarks[index].let { Offset(it.x() * aspectRatio, it.y()) }

            val right = eyeDirection(point(33), point(133), point(159), point(145), point(468))
            val left = eyeDirection(point(362), point(263), point(386), point(374), point(473))
            val direction = when {
                right == null -> left ?: return null
                left == null -> right
                else -> (right + left) / 2f
            }

            // CameraX analysis frames from the front camera are unmirrored.
            return GazeDirection(
                x = (-direction.x * 5f).coerceIn(-1f, 1f),
                y = (-direction.y * 8f).coerceIn(-1f, 1f),
            )
        }

        private fun eyeDirection(start: Offset, end: Offset, top: Offset, bottom: Offset, iris: Offset): Offset? {
            val width = end - start
            val widthSquared = width.getDistanceSquared()
            if (!widthSquared.isFinite() || widthSquared < 0.0001f) return null

            val down = Offset(-width.y, width.x)
            val lidSpan = bottom - top
            val openness = (lidSpan.x * down.x + lidSpan.y * down.y) / widthSquared
            if (!openness.isFinite() || openness < 0.12f) return null

            val horizontal = iris - (start + end) / 2f
            val vertical = iris - (top + bottom) / 2f
            val x = (horizontal.x * width.x + horizontal.y * width.y) / widthSquared
            val y = (vertical.x * down.x + vertical.y * down.y) / widthSquared
            return if (x.isFinite() && y.isFinite()) Offset(x, y) else null
        }
    }
}
