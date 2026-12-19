# Bunc.toAndroid is only called from Rust over JNI, so R8 can't see it's used.
-keep class com.buneco.bunconnect.Bunc { *; }

# ML Kit (Google's code scanner: Scan, pairing QR) creates its component registrars by reflection from names
# in the manifest. R8 full mode drops constructors it can't see called, so the registrars were never made and
# GmsBarcodeScanning.getClient threw a NullPointerException.
-keep class * implements com.google.firebase.components.ComponentRegistrar { <init>(); }
