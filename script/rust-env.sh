# Allow local build tools without changing the user's shell configuration.
if [ -d .tools/bin ]; then
  export PATH="$PWD/.tools/bin:$PATH"
fi
if [ -z "${ANDROID_HOME:-}" ] && [ -z "${ANDROID_SDK_ROOT:-}" ] && [ -d .tools/android-sdk/platform-tools ]; then
  export ANDROID_HOME="$PWD/.tools/android-sdk"
  export PATH="$ANDROID_HOME/platform-tools:$PATH"
fi
if [ -x .tools/cargo/bin/rustup ]; then
  export RUSTUP_HOME="$PWD/.tools/rustup" CARGO_HOME="$PWD/.tools/cargo"
  export PATH="$CARGO_HOME/bin:$PATH"
fi
