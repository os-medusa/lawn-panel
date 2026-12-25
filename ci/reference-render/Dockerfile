# Exact official linux/amd64 Arch base manifest, resolved from Docker Hub.
FROM archlinux:base@sha256:4d20337386fe97f8da4f9815250ea19adbb813db31a8e2cf47d9c8dceefd6c7b
SHELL ["/bin/bash", "-euo", "pipefail", "-c"]
# Build dependencies installed in a disposable image, never on the user's
# machine. Do not start system services or install the full desktop/session.
RUN pacman -Syu --needed --noconfirm \
    base-devel cmake ninja gtest python python-pillow dbus curl gnupg \
    fontconfig freetype2 harfbuzz icu lcms2 \
    wayland wayland-protocols libxkbcommon libdrm libinput seatd libglvnd \
    mesa libxcb pam libpipewire systemd-libs gettext \
    libpng libjpeg-turbo expat libwebp libtiff libheif libjxl
COPY signed-packages.tsv fonts.tsv fonts.conf install-pinned-deps.sh /opt/reference/
RUN bash /opt/reference/install-pinned-deps.sh && pacman -Scc --noconfirm
# Match the hosted runner UID/GID for writable evidence and an actual
# passwd identity for D-Bus EXTERNAL auth; runtime is never root.
ARG REFERENCE_UID=1001
ARG REFERENCE_GID=1001
RUN test "$REFERENCE_UID" -gt 0 && test "$REFERENCE_GID" -gt 0 && \
    ! getent passwd "$REFERENCE_UID" >/dev/null && \
    (getent group "$REFERENCE_GID" >/dev/null || groupadd --gid "$REFERENCE_GID" reference) && \
    useradd --uid "$REFERENCE_UID" --gid "$REFERENCE_GID" --no-create-home --home-dir /tmp/ref-home --shell /usr/bin/nologin reference
