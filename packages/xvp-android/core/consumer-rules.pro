# All registered functions have to stay, or the library does not load.
-keepnames class com.xvpfoundation.xvp.Native
-keepclassmembers,includedescriptorclasses class com.xvpfoundation.xvp.Native { native <methods>; }
# Android looks for these by name when it reads a parcel.
-keepclassmembers class com.xvpfoundation.xvp.** implements android.os.Parcelable { public static final ** CREATOR; }
# What Rust calls by name.
-keepclassmembers,includedescriptorclasses class com.xvpfoundation.xvp.** {
    @com.xvpfoundation.xvp.UsedByNative <methods>;
}
