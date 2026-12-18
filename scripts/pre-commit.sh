#! /usr/bin/env bash

export RUSTFLAGS="-Dwarnings"
export RUSTDOCFLAGS="--cfg docsrs -Dwarnings"
export RUSTC_BOOTSTRAP=1 # Allow unstable -Z flags

set -e
set -x

testThisCrate() {
  cargo --version
  cargo fmt --check
  cargo clippy --all-features
  cargo test
  cargo test --all-features
  cargo doc --no-deps -Zrustdoc-map --all-features
}

testThisCrate

for crate in crates/*; do
  cd $crate
  testThisCrate
  cd ../..
done
  

# if command -v cargo-rdme 2>&1 >/dev/null; then
#   cargo-rdme --check
# else
#   echo "Skip cargo-rdme (not installed)"
# fi
