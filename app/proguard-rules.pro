-keep class com.bandori.pet.live2d.NativeLive2D { *; }
-keep class com.bandori.pet.floating.FloatingLive2DOverlayService { *; }
-keep class com.bandori.pet.wallpaper.Live2DWallpaperService { *; }
-keep class com.github.luben.zstd.ZstdInputStreamNoFinalizer { *; }

# MediaPipe's native runtime looks up framework classes, methods, and callbacks by name.
-keep interface com.google.mediapipe.framework.PacketListCallback { *; }
-keep interface com.google.mediapipe.framework.TextureReleaseCallback { *; }
-keep class com.google.mediapipe.framework.Packet {
    public static *** create(...);
    public long getNativeHandle();
    public void release();
}
-keep class com.google.mediapipe.framework.PacketCreator {
    *** releaseWithSyncToken(...);
}
-keep class com.google.mediapipe.framework.MediaPipeException {
    <init>(int, byte[]);
}
-keep class com.google.mediapipe.framework.ProtoUtil$SerializedMessage { *; }

# Protobuf Lite resolves generated message fields by their original names at runtime.
-keepclassmembers class * extends com.google.protobuf.GeneratedMessageLite {
    <fields>;
}

# Flogger finds the logging class from stack frames during MediaPipe initialization.
-keep class com.google.common.flogger.** { *; }
