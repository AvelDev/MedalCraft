# The oldest supported system: the program needs its glibc (2.39) or a newer one.
# Used by scripts/release.ps1; the sources come as a tar file at run time.
FROM ubuntu:24.04
RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      build-essential pkg-config clang libclang-dev curl ca-certificates python3 file git xz-utils \
      libpipewire-0.3-dev libdbus-1-dev libudev-dev libasound2-dev libfontconfig-dev \
      libwayland-dev libxkbcommon-dev libx11-dev libxcb1-dev libx11-xcb-dev \
      libxcb-shape0-dev libxcb-xfixes0-dev libegl1-mesa-dev \
 && rm -rf /var/lib/apt/lists/*
RUN curl -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain none
ENV PATH=/root/.cargo/bin:$PATH CARGO_TARGET_DIR=/cache/target
# Not /build: that is also a folder in the target of Cargo, and package-linux.sh looks for this name.
WORKDIR /medalcraft-source
