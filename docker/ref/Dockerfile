# Reference ImageMagick 7.1.2-38 images (Q8 / Q16 / Q16-HDRI) built from
# pinned sources. Base image and every source are digest/sha256 pinned;
# see docker/ref/sources.lock and docker/ref/configure.txt.

FROM ubuntu:24.04@sha256:b70dd3c4c01054b2d52f59986b17a9b070612a0a8eee1bc8a8dde885bd120e18 AS base

# ---------------------------------------------------------------------------
# Stage 1: pinned delegates, built from source into /usr/local.
# This stage does not depend on CONFIG, so it is shared by all three builds.
# ---------------------------------------------------------------------------
FROM base AS deps

ENV DEBIAN_FRONTEND=noninteractive
ENV CFLAGS="-O2 -fPIC"
ENV LDFLAGS="-L/usr/local/lib -Wl,-rpath,/usr/local/lib"
ENV PKG_CONFIG_PATH="/usr/local/lib/pkgconfig:/usr/local/lib/x86_64-linux-gnu/pkgconfig"

RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        build-essential \
        ca-certificates \
        cmake \
        nasm \
        pkg-config \
    && rm -rf /var/lib/apt/lists/*

# Pinned source archives (sha256 verified by ADD --checksum).
ADD --checksum=sha256:9a93b2b7dfdac77ceba5a558a580e74667dd6fede4585b91eefb60f03b72df23 \
    https://github.com/madler/zlib/releases/download/v1.3.1/zlib-1.3.1.tar.gz /src/zlib-1.3.1.tar.gz
ADD --checksum=sha256:631a4c58ea6c10c81f160c4b21fa8495b715d251698ebc2552077e8450f30454 \
    https://github.com/pnggroup/libpng/archive/refs/tags/v1.6.47.tar.gz /src/libpng-1.6.47.tar.gz
ADD --checksum=sha256:9564c72b1dfd1d6fe6274c5f95a8d989b59854575d4bbee44ade7bc17aa9bc93 \
    https://github.com/libjpeg-turbo/libjpeg-turbo/releases/download/3.1.0/libjpeg-turbo-3.1.0.tar.gz /src/libjpeg-turbo-3.1.0.tar.gz
ADD --checksum=sha256:67160e3457365ab96c5b3286a0903aa6e78bdc44c4bc737d2e486bcecb6ba976 \
    https://download.osgeo.org/libtiff/tiff-4.7.0.tar.gz /src/tiff-4.7.0.tar.gz
ADD --checksum=sha256:7d6fab70cf844bf6769077bd5d7a74893f8ffd4dfb42861745750c63c2a5c92c \
    https://storage.googleapis.com/downloads.webmproject.org/releases/webp/libwebp-1.5.0.tar.gz /src/libwebp-1.5.0.tar.gz
ADD --checksum=sha256:5c3a8e78f7b24c20b25b54ee575d6daa40007a5f4eea2845861c3409b3021747 \
    https://download.savannah.gnu.org/releases/freetype/freetype-2.13.3.tar.gz /src/freetype-2.13.3.tar.gz
ADD --checksum=sha256:d873d34ad8b9b4cea010631f1a6228d2087475e4dc5e763eb81acc23d9d45a51 \
    https://github.com/mm2/Little-CMS/releases/download/lcms2.16/lcms2-2.16.tar.gz /src/lcms2-2.16.tar.gz
ADD --checksum=sha256:aa34b21b0dd7d1d60717420bd2310b4d83a67fcdc4d17f0647309f7b6eaeccfe \
    https://github.com/ImageMagick/ImageMagick/archive/66f4398441a0cdc08324962a98b0c472f7df0cee.tar.gz /src/ImageMagick-66f4398441a0cdc08324962a98b0c472f7df0cee.tar.gz

# zlib
RUN cd /src \
    && tar xzf zlib-1.3.1.tar.gz \
    && cd zlib-1.3.1 \
    && ./configure --prefix=/usr/local \
    && make -j"$(nproc)" \
    && make install \
    && ldconfig

# libpng
RUN cd /src \
    && tar xzf libpng-1.6.47.tar.gz \
    && cd libpng-1.6.47 \
    && ./configure --prefix=/usr/local --disable-static \
    && make -j"$(nproc)" \
    && make install \
    && ldconfig

# libjpeg-turbo
RUN cd /src \
    && tar xzf libjpeg-turbo-3.1.0.tar.gz \
    && cd libjpeg-turbo-3.1.0 \
    && cmake -S . -B build \
        -DCMAKE_INSTALL_PREFIX=/usr/local \
        -DCMAKE_INSTALL_LIBDIR=lib \
        -DENABLE_STATIC=OFF \
        -DWITH_SIMD=ON \
    && cmake --build build -j"$(nproc)" \
    && cmake --install build \
    && ldconfig

# libtiff (no lzma/zstd/jbig/lerc/webp/libdeflate to keep the dependency set
# limited to the pinned delegate sources in sources.lock)
RUN cd /src \
    && tar xzf tiff-4.7.0.tar.gz \
    && cd tiff-4.7.0 \
    && ./configure --prefix=/usr/local --disable-static \
        --disable-lzma --disable-zstd --disable-jbig --disable-lerc \
        --disable-webp --disable-libdeflate --without-x \
    && make -j"$(nproc)" \
    && make install \
    && ldconfig

# libwebp
RUN cd /src \
    && tar xzf libwebp-1.5.0.tar.gz \
    && cd libwebp-1.5.0 \
    && cmake -S . -B build \
        -DCMAKE_INSTALL_PREFIX=/usr/local \
        -DCMAKE_INSTALL_LIBDIR=lib \
        -DBUILD_SHARED_LIBS=ON \
        -DWEBP_BUILD_ANIM_UTILS=OFF \
        -DWEBP_BUILD_CWEBP=OFF \
        -DWEBP_BUILD_DWEBP=OFF \
        -DWEBP_BUILD_GIF2WEBP=OFF \
        -DWEBP_BUILD_IMG2WEBP=OFF \
        -DWEBP_BUILD_VWEBP=OFF \
        -DWEBP_BUILD_WEBPINFO=OFF \
        -DWEBP_BUILD_WEBPMUX=OFF \
        -DWEBP_BUILD_EXTRAS=OFF \
        -DWEBP_BUILD_LIBWEBPMUX=OFF \
    && cmake --build build -j"$(nproc)" \
    && cmake --install build \
    && ldconfig

# freetype (bzip2/brotli/harfbuzz disabled: not part of the pinned set)
RUN cd /src \
    && tar xzf freetype-2.13.3.tar.gz \
    && cd freetype-2.13.3 \
    && ./configure --prefix=/usr/local --disable-static \
        --without-bzip2 --without-brotli --without-harfbuzz \
    && make -j"$(nproc)" \
    && make install \
    && ldconfig

# lcms2
RUN cd /src \
    && tar xzf lcms2-2.16.tar.gz \
    && cd lcms2-2.16 \
    && ./configure --prefix=/usr/local --disable-static \
    && make -j"$(nproc)" \
    && make install \
    && ldconfig

# ---------------------------------------------------------------------------
# Stage 2: ImageMagick 7.1.2-38, configuration selected by CONFIG.
# ---------------------------------------------------------------------------
FROM deps AS im

ARG CONFIG=q16

RUN set -eux; \
    case "$CONFIG" in \
        q8)       QD=8;  HDRI=--disable-hdri ;; \
        q16)      QD=16; HDRI=--disable-hdri ;; \
        q16-hdri) QD=16; HDRI=--enable-hdri ;; \
        *) echo "unknown CONFIG: $CONFIG" >&2; exit 1 ;; \
    esac; \
    cd /src; \
    tar xzf ImageMagick-66f4398441a0cdc08324962a98b0c472f7df0cee.tar.gz; \
    cd ImageMagick-66f4398441a0cdc08324962a98b0c472f7df0cee; \
    ./configure --prefix=/usr/local --with-quantum-depth="$QD" "$HDRI" \
        --with-freetype --with-lcms --with-png --with-jpeg --with-tiff --with-webp \
        --without-x --without-perl --disable-openmp; \
    make -j"$(nproc)"; \
    make install; \
    ldconfig; \
    magick -version

# ---------------------------------------------------------------------------
# Stage 3: runtime image. Contains /usr/local (ImageMagick 7.1.2-38 and its
# pinned delegates) plus clang-18 and its headers (needed by Task 3's AST
# inventory); no compilers or build trees from the builder stage are copied.
# ---------------------------------------------------------------------------
FROM base AS runtime

ARG CONFIG=q16
LABEL org.opencontainers.image.title="magick-rs reference ImageMagick 7.1.2-38" \
      org.opencontainers.image.description="ImageMagick 7.1.2-38 reference for magick-rs differential harness" \
      org.opencontainers.image.source="https://github.com/hermespromox/magick-rs" \
      org.opencontainers.image.version="7.1.2-38" \
      magick-rs.config="${CONFIG}"

ENV DEBIAN_FRONTEND=noninteractive

# clang-18 pinned from Ubuntu noble; apt pulls libc6-dev, libclang-cpp18,
# libllvm18 and binutils (nm) as dependencies.
RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        clang-18=1:18.1.3-1ubuntu1 \
    && rm -rf /var/lib/apt/lists/* \
    && ldconfig

COPY --from=im /usr/local /usr/local
RUN ldconfig

ENTRYPOINT ["magick"]
