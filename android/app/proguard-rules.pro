# Bunc.toAndroid is only called from Rust over JNI, so R8 can't see it's used.
-keep class com.buneco.bunconnect.Bunc { *; }
