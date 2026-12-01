package com.bandori.pet.live2d

import kotlin.math.atan2
import kotlin.math.hypot

internal data class HeadAngles(val yaw: Float, val pitch: Float, val roll: Float) {
    companion object {
        fun fromFaceMatrix(matrix: FloatArray): HeadAngles? {
            if (matrix.size != 16) return null

            // MediaPipe returns the canonical-to-camera transform in column-major order.
            // Mirror yaw and make positive pitch look up. Positive MediaPipe roll tips
            // toward screen-right in the mirrored view, matching Cubism's roll convention.
            val yaw = -atan2(-matrix[2], hypot(matrix[0], matrix[1]))
            val pitch = -atan2(matrix[6], matrix[10])
            val roll = atan2(matrix[1], matrix[0])
            if (!yaw.isFinite() || !pitch.isFinite() || !roll.isFinite()) return null

            return HeadAngles(yaw.toModelDegrees(), pitch.toModelDegrees(), roll.toModelDegrees())
        }

        private fun Float.toModelDegrees(): Float = Math.toDegrees(toDouble()).toFloat().coerceIn(-30f, 30f)
    }
}

internal data class CameraFacePose(val head: HeadAngles?, val eyes: GazeDirection?)
