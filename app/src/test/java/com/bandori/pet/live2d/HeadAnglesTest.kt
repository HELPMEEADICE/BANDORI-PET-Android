package com.bandori.pet.live2d

import kotlin.math.cos
import kotlin.math.sin
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class HeadAnglesTest {
    @Test
    fun translationDoesNotTurnTheModelHead() {
        val matrix = identity().apply {
            this[12] = -8f
            this[13] = 4f
            this[14] = -50f
        }

        val pose = requireNotNull(HeadAngles.fromFaceMatrix(matrix))
        assertEquals(0f, pose.yaw, 0.001f)
        assertEquals(0f, pose.pitch, 0.001f)
        assertEquals(0f, pose.roll, 0.001f)
    }

    @Test
    fun extractsMirroredHeadRotationFromColumnMajorMatrix() {
        val radians = Math.toRadians(20.0)
        val c = cos(radians).toFloat()
        val s = sin(radians).toFloat()
        val yaw = identity().apply {
            this[0] = c
            this[2] = -s
            this[8] = s
            this[10] = c
        }
        val pitch = identity().apply {
            this[5] = c
            this[6] = s
            this[9] = -s
            this[10] = c
        }
        val roll = identity().apply {
            this[0] = c
            this[1] = s
            this[4] = -s
            this[5] = c
        }

        assertEquals(-20f, requireNotNull(HeadAngles.fromFaceMatrix(yaw)).yaw, 0.001f)
        assertEquals(-20f, requireNotNull(HeadAngles.fromFaceMatrix(pitch)).pitch, 0.001f)
        assertEquals(-20f, requireNotNull(HeadAngles.fromFaceMatrix(roll)).roll, 0.001f)
        assertNull(HeadAngles.fromFaceMatrix(floatArrayOf()))
    }

    private fun identity(): FloatArray = FloatArray(16).apply {
        this[0] = 1f
        this[5] = 1f
        this[10] = 1f
        this[15] = 1f
    }
}
