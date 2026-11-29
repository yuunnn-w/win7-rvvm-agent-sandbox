# SPDX-License-Identifier: GPL-3.0-only
# The deployment machine is offline: the toolchain is preinstalled in the template,
# so nothing here may require a package manager at run time.
export CCACHE_DIR=${CCACHE_DIR:-/var/cache/ccache}
