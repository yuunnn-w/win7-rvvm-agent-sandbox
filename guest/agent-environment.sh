# SPDX-License-Identifier: GPL-3.0-only
# The deployment machine is offline: the toolchain is preinstalled in the template,
# so nothing here may require a package manager at run time.
export CCACHE_DIR=${CCACHE_DIR:-/var/cache/ccache}
# rustup-managed toolchains live in the image (image/preseed-rustup.sh); the
# distribution's own rust/cargo stays under /usr/bin as a fallback. /usr/local/bin
# has wrapper commands, so non-login shells (ssh host cargo ...) work too.
export RUSTUP_HOME=${RUSTUP_HOME:-/opt/rustup}
export CARGO_HOME=${CARGO_HOME:-/opt/cargo}
