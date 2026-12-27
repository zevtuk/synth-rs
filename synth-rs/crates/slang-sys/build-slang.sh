#!/usr/bin/env bash
# Run from the Cargo workspace. Keep the checkout and generated files under build/.
set -euo pipefail
revision=e0b33f942c8692e186330a6749b2a388ba4ec52f
if [[ ! -d build/slang ]]; then
    git clone --depth 1 --branch v9.1 https://github.com/MikePopoloski/slang.git build/slang
fi
if [[ $(git -C build/slang rev-parse HEAD) != "$revision" ]]; then
    echo "Expected slang v9.1 at $revision in build/slang" >&2
    exit 1
fi
cmake -S build/slang -B build/slang-out -G Ninja -DCMAKE_FIND_NO_INSTALL_PREFIX=ON \
    -DSLANG_INCLUDE_TOOLS=OFF -DSLANG_INCLUDE_TESTS=OFF \
    -DCMAKE_BUILD_TYPE=Release -DCMAKE_CXX_FLAGS_RELEASE="-O1 -DNDEBUG" \
    -DCMAKE_INSTALL_PREFIX="$PWD/build/install"
cmake --build build/slang-out --parallel "${JOBS:-4}"
cmake --install build/slang-out
