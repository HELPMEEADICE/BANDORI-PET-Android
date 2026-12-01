-keep class com.bandori.pet.live2d.NativeLive2D { *; }
-keep class com.bandori.pet.floating.FloatingLive2DOverlayService { *; }
-keep class com.bandori.pet.wallpaper.Live2DWallpaperService { *; }
-keep class com.github.luben.zstd.ZstdInputStreamNoFinalizer { *; }

# MediaPipe's native runtime looks up framework classes, methods, and callbacks by name.
-keep class com.google.mediapipe.framework.** { *; }
