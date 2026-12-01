package com.bandori.pet.live2d

import com.google.mediapipe.tasks.components.containers.NormalizedLandmark
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class GazeDirectionTest {
    @Test
    fun centeredIrisesKeepTheModelLookingForward() {
        val gaze = requireNotNull(GazeDirection.fromLandmarks(eyes(), 1f))

        assertEquals(0f, gaze.x, 0.001f)
        assertEquals(0f, gaze.y, 0.001f)
    }

    @Test
    fun frontCameraHorizontalDirectionIsMirroredAndUpIsPositive() {
        val gaze = requireNotNull(GazeDirection.fromLandmarks(eyes(irisX = -0.02f, irisY = -0.01f), 1f))

        assertEquals(0.5f, gaze.x, 0.001f)
        assertEquals(0.4f, gaze.y, 0.001f)
    }

    @Test
    fun invalidLandmarksAndClosedEyesDoNotMoveTheModel() {
        assertNull(GazeDirection.fromLandmarks(emptyList(), 1f))
        assertNull(GazeDirection.fromLandmarks(eyes(lidOffset = 0.005f), 1f))
    }

    @Test
    fun aSingleVisibleEyeCanDriveTracking() {
        val landmarks = eyes(irisX = -0.02f).toMutableList()
        landmarks[386] = landmarks[374]

        val gaze = requireNotNull(GazeDirection.fromLandmarks(landmarks, 1f))
        assertEquals(0.5f, gaze.x, 0.001f)
    }

    private fun eyes(irisX: Float = 0f, irisY: Float = 0f, lidOffset: Float = 0.03f): List<NormalizedLandmark> {
        val landmarks = MutableList(478) { NormalizedLandmark.create(0f, 0f, 0f) }
        fun setEye(center: Float, start: Int, end: Int, top: Int, bottom: Int, iris: Int) {
            landmarks[start] = NormalizedLandmark.create(center - 0.1f, 0.5f, 0f)
            landmarks[end] = NormalizedLandmark.create(center + 0.1f, 0.5f, 0f)
            landmarks[top] = NormalizedLandmark.create(center, 0.5f - lidOffset, 0f)
            landmarks[bottom] = NormalizedLandmark.create(center, 0.5f + lidOffset, 0f)
            landmarks[iris] = NormalizedLandmark.create(center + irisX, 0.5f + irisY, 0f)
        }
        setEye(0.25f, 33, 133, 159, 145, 468)
        setEye(0.75f, 362, 263, 386, 374, 473)
        return landmarks
    }
}
