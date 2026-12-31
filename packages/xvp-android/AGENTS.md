# Android SDK

- Trace callbacks to the thread that owns the state they change. Check what happens if the player closes before a queued callback runs.
- Try detaching and replacing the video surface during playback. Check who releases each native window.
- Keep JNI local references on their calling thread and within their lifetime. Track who releases any global reference.
