# AtriOS Control — R8 rules

# Keep annotations/generic signatures used by Compose and Kotlin runtime.
-keepattributes Signature,*Annotation*,InnerClasses,EnclosingMethod

# WebView JavaScript bridge (if any is added later).
-keepclassmembers class * {
    @android.webkit.JavascriptInterface <methods>;
}

# The client calls BluetoothDevice#createRfcommSocket(int) via reflection.
-keepclassmembers class android.bluetooth.BluetoothDevice {
    public java.lang.Object createRfcommSocket(int);
}
