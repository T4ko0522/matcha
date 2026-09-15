FROM swift@sha256:dd115b20969a2acf74c8dcf6da7c4aeda086053c27453dad59052a65bafc8d0c

ARG HAZKEY_REVISION=23c78b1a35f828288061145c6dfc73dc53916667

RUN apt-get update \
    && DEBIAN_FRONTEND=noninteractive apt-get install --yes --no-install-recommends \
        cmake \
        git \
        ninja-build \
        patch \
        protobuf-compiler \
        python3 \
        python3-protobuf \
    && rm -rf /var/lib/apt/lists/*

RUN git clone --filter=blob:none https://github.com/7ka-Hiira/hazkey.git /src/hazkey \
    && git -C /src/hazkey checkout "$HAZKEY_REVISION" \
    && git -C /src/hazkey submodule update --init --recursive

ARG ENABLE_ZENZAI=OFF

RUN cmake -S /src/hazkey/hazkey-server -B /build/hazkey -G Ninja \
        -DCMAKE_BUILD_TYPE=Release \
        -DGGML_VULKAN=OFF \
        -DHAZKEY_SERVER_ENABLE_ZENZAI="$ENABLE_ZENZAI" \
        -DHAZKEY_SERVER_BUILD_LLAMA_LIBS="$ENABLE_ZENZAI" \
        -DHAZKEY_SERVER_INSTALL_LLAMA_LIBS=OFF \
        -DHAZKEY_SERVER_INSTALL_DICTIONARY=OFF \
        -DHAZKEY_SERVER_STATIC_SWIFT_STDLIB=ON

# The converter revision pinned by hazkey declares two GGML mocks twice when
# Zenzai is disabled. Resolve first so the checkout exists, then apply the
# source-level fix with context; patch(1) fails if upstream content drifts.
COPY containers/hazkey-a0/patches/azookey-remove-duplicate-ggml-mocks.patch /tmp/
RUN swift package \
        --package-path /src/hazkey/hazkey-server \
        --scratch-path /build/hazkey/swift-build \
        resolve \
    && patch -d /build/hazkey/swift-build/checkouts/AzooKeyKanaKanjiConverter -p1 \
        < /tmp/azookey-remove-duplicate-ggml-mocks.patch \
    && cmake --build /build/hazkey \
    && install -m 0755 /build/hazkey/swift-build/release/hazkey-server /opt/hazkey-server \
    && if [ "$ENABLE_ZENZAI" = ON ]; then \
        mkdir -p /opt/hazkey/libllama \
        && cp -a /build/hazkey/bin/*.so* /opt/hazkey/libllama/; \
    fi

RUN mkdir -p /opt/matcha /opt/hazkey \
    && cp -a /src/hazkey/hazkey-server/azooKey_dictionary_storage/Dictionary /opt/hazkey/Dictionary \
    && protoc --proto_path=/src/hazkey/protocol \
        --python_out=/opt/matcha \
        /src/hazkey/protocol/base.proto \
        /src/hazkey/protocol/commands.proto \
        /src/hazkey/protocol/config.proto

COPY adapters/hazkey_ipc_adapter.py /opt/matcha/hazkey_ipc_adapter.py

WORKDIR /opt/matcha
ENTRYPOINT ["python3", "/opt/matcha/hazkey_ipc_adapter.py", "--server", "/opt/hazkey-server", "--dictionary", "/opt/hazkey/Dictionary", "--build-id", "hazkey-23c78b1a35f828288061145c6dfc73dc53916667-a0"]
