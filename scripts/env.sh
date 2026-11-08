# Source me: `source scripts/env.sh`
# User-local toolchain for building Lectern (desktop + Android).

if [ -f "$HOME/.cargo/env" ]; then . "$HOME/.cargo/env"; fi

if [ -z "${JAVA_HOME:-}" ] || [ ! -x "${JAVA_HOME:-}/bin/java" ]; then
  for _j in "$HOME"/.local/jdk/jdk-17*; do
    [ -d "$_j" ] && JAVA_HOME="$_j"
  done
  unset _j
fi
export JAVA_HOME

export ANDROID_HOME="${ANDROID_HOME:-$HOME/Android/Sdk}"
export ANDROID_SDK_ROOT="$ANDROID_HOME"

if [ -z "${NDK_HOME:-}" ] || [ ! -d "${NDK_HOME:-}" ]; then
  for _n in "$ANDROID_HOME"/ndk/*; do
    [ -d "$_n" ] && NDK_HOME="$_n"
  done
  unset _n
fi
export NDK_HOME
export ANDROID_NDK_HOME="$NDK_HOME"

export PATH="$HOME/.cargo/bin:$JAVA_HOME/bin:$ANDROID_HOME/platform-tools:$ANDROID_HOME/cmdline-tools/latest/bin:$PATH"
