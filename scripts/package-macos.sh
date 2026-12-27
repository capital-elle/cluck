#!/usr/bin/env bash
set -euo pipefail
umask 022

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
out_dir="${1:-${repo_root}/dist}"
runtime_dir="${CLUCK_RUNTIME_DIR:-${repo_root}/runtime/build}"
bin_path="${repo_root}/target/release/cluck"
abi_header="${repo_root}/include/clu/abi.h"
bdwgc_readme="${runtime_dir}/_deps/bdwgc-src/README.md"
cctz_license="${runtime_dir}/_deps/cctz-src/LICENSE.txt"

if [[ "$(uname -s)" != "Darwin" ]]; then
  echo "error: scripts/package-macos.sh must run on macOS" >&2
  exit 1
fi

version="$(sed -n 's/^version = "\([^"]*\)"/\1/p' "${repo_root}/Cargo.toml" | head -n 1)"
if [[ -z "${version}" ]]; then
  echo "error: could not read package version from Cargo.toml" >&2
  exit 1
fi

host_arch="$(uname -m)"
case "${host_arch}" in
  arm64)
    target="aarch64-apple-darwin"
    expected_llvm_lib="/opt/homebrew/opt/llvm@22/lib/libLLVM.dylib"
    ;;
  x86_64)
    target="x86_64-apple-darwin"
    expected_llvm_lib="/usr/local/opt/llvm@22/lib/libLLVM.dylib"
    ;;
  *)
    echo "error: unsupported macOS architecture: ${host_arch}" >&2
    exit 1
    ;;
esac

for path in "${bin_path}" "${runtime_dir}/libcluck.a" "${abi_header}" "${bdwgc_readme}" "${cctz_license}"; do
  if [[ ! -f "${path}" ]]; then
    echo "error: required build input not found: ${path}" >&2
    exit 1
  fi
done

linked_llvm="$(otool -L "${bin_path}" | awk '/libLLVM/ {print $1}')"
if [[ "${linked_llvm}" != "${expected_llvm_lib}" ]]; then
  echo "error: expected ${bin_path} to link ${expected_llvm_lib}, got: ${linked_llvm:-<none>}" >&2
  exit 1
fi

work_dir="$(mktemp -d)"
trap 'rm -rf "${work_dir}"' EXIT

mkdir -p "${out_dir}"

# Collect third-party notices for libraries statically embedded in libcluck.a.
notices="${work_dir}/THIRD_PARTY_NOTICES.txt"
{
  printf 'This distribution includes libcluck.a, which statically embeds bdwgc and cctz.\n\n'
  printf '=== bdwgc (Boehm-Demers-Weiser GC) ===\n\n'
  awk '/^## Copyright & Warranty$/{flag=1} flag{print}' "${bdwgc_readme}"
  printf '\n=== cctz ===\n\n'
  cat "${cctz_license}"
} > "${notices}"

# Stage the release tarball.
tar_name="cluck-${version}-${target}"
tar_root="${work_dir}/${tar_name}"
install -d "${tar_root}/bin" "${tar_root}/lib" "${tar_root}/include/clu"
install -m 0755 "${bin_path}" "${tar_root}/bin/cluck"
# Re-sign ad-hoc after stripping; Apple Silicon rejects invalidated Mach-O signatures.
strip -x "${tar_root}/bin/cluck"
codesign --force --sign - "${tar_root}/bin/cluck"
codesign --verify --strict "${tar_root}/bin/cluck"
install -m 0644 "${runtime_dir}/libcluck.a" "${tar_root}/lib/libcluck.a"
install -m 0644 "${abi_header}" "${tar_root}/include/clu/abi.h"
install -m 0644 "${repo_root}/README.md" "${tar_root}/README.md"
install -m 0644 "${repo_root}/LICENSE" "${tar_root}/LICENSE"
install -m 0644 "${notices}" "${tar_root}/THIRD_PARTY_NOTICES.txt"

COPYFILE_DISABLE=1 tar -C "${work_dir}" --uid 0 --gid 0 --numeric-owner \
  -czf "${out_dir}/${tar_name}.tar.gz" "${tar_name}"

echo "Built:"
echo "  ${out_dir}/${tar_name}.tar.gz"
