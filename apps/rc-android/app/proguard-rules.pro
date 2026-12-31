# Rust resolves the JNI entry points and 5-slot callback names at runtime.
-keep class com.rc.android.nativebridge.RcNative { native <methods>; }
-keep interface com.rc.android.nativebridge.NativeCallback { <methods>; }
-keepclassmembers class * implements com.rc.android.nativebridge.NativeCallback {
    public void onStatePatch(int, java.lang.String);
    public void onBinary(long, int, java.lang.String, byte[]);
    public void onCursorPos(long, float, float, boolean);
    public void onVideoFrame(long, int, boolean, int, int, long, int, int, java.nio.ByteBuffer);
    public void onAudioRouteChanged();
}

-assumenosideeffects class android.util.Log {
    public static int v(java.lang.String, java.lang.String);
    public static int v(java.lang.String, java.lang.String, java.lang.Throwable);
    public static int d(java.lang.String, java.lang.String);
    public static int d(java.lang.String, java.lang.String, java.lang.Throwable);
}
