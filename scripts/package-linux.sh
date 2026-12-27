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

version="$(sed -n 's/^version = "\([^"]*\)"/\1/p' "${repo_root}/Cargo.toml" | head -n 1)"
if [[ -z "${version}" ]]; then
  echo "error: could not read package version from Cargo.toml" >&2
  exit 1
fi

host_arch="$(uname -m)"
case "${host_arch}" in
  x86_64)
    target="x86_64-unknown-linux-gnu"
    deb_arch="amd64"
    ;;
  aarch64)
    target="aarch64-unknown-linux-gnu"
    deb_arch="arm64"
    ;;
  *)
    echo "error: unsupported architecture: ${host_arch}" >&2
    exit 1
    ;;
esac

for path in "${bin_path}" "${runtime_dir}/libcluck.a" "${abi_header}" "${bdwgc_readme}" "${cctz_license}"; do
  if [[ ! -f "${path}" ]]; then
    echo "error: required build input not found: ${path}" >&2
    exit 1
  fi
done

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
strip --strip-unneeded "${tar_root}/bin/cluck"
install -m 0644 "${runtime_dir}/libcluck.a" "${tar_root}/lib/libcluck.a"
install -m 0644 "${abi_header}" "${tar_root}/include/clu/abi.h"
install -m 0644 "${repo_root}/README.md" "${tar_root}/README.md"
install -m 0644 "${repo_root}/LICENSE" "${tar_root}/LICENSE"
install -m 0644 "${notices}" "${tar_root}/THIRD_PARTY_NOTICES.txt"

tar -C "${work_dir}" --owner=0 --group=0 --numeric-owner \
  -czf "${out_dir}/${tar_name}.tar.gz" "${tar_name}"

# Compute shared-library dependencies for the .deb from the staged binary.
shlibs_dir="${work_dir}/shlibs"
install -d "${shlibs_dir}/debian"
cat > "${shlibs_dir}/debian/control" <<'EOF'
Source: cluck
Maintainer: Beth LeBeau <https://github.com/capital-elle/cluck>

Package: cluck
Architecture: any
EOF
(cd "${shlibs_dir}" && dpkg-shlibdeps -O "${tar_root}/bin/cluck") > "${work_dir}/shlibs.out"
shlibs_depends="$(sed -n 's/^shlibs:Depends=//p' "${work_dir}/shlibs.out")"
if [[ -n "${shlibs_depends}" ]]; then
  deb_depends="${shlibs_depends}, g++ | clang"
else
  deb_depends="g++ | clang"
fi

# Stage the Debian package.
deb_name="cluck_${version}_${deb_arch}"
deb_root="${work_dir}/${deb_name}"
install -d \
  "${deb_root}/DEBIAN" \
  "${deb_root}/usr/bin" \
  "${deb_root}/usr/lib" \
  "${deb_root}/usr/include/clu" \
  "${deb_root}/usr/share/doc/cluck"
install -m 0755 "${tar_root}/bin/cluck" "${deb_root}/usr/bin/cluck"
install -m 0644 "${tar_root}/lib/libcluck.a" "${deb_root}/usr/lib/libcluck.a"
install -m 0644 "${tar_root}/include/clu/abi.h" "${deb_root}/usr/include/clu/abi.h"
install -m 0644 "${repo_root}/README.md" "${deb_root}/usr/share/doc/cluck/README.md"
{
  cat "${repo_root}/LICENSE"
  printf '\n'
  cat "${notices}"
} > "${deb_root}/usr/share/doc/cluck/copyright"
chmod 0644 "${deb_root}/usr/share/doc/cluck/copyright"

cat > "${deb_root}/DEBIAN/control" <<EOF
Package: cluck
Version: ${version}
Section: devel
Priority: optional
Architecture: ${deb_arch}
Maintainer: Beth LeBeau <https://github.com/capital-elle/cluck>
Depends: ${deb_depends}
Homepage: https://github.com/capital-elle/cluck
Description: CLU compiler (kinda) and runtime library
 cluck compiles CLU source files using LLVM and links them against
 libcluck, which bundles the Boehm garbage collector and cctz.
EOF
chmod 0644 "${deb_root}/DEBIAN/control"

dpkg-deb --root-owner-group --build "${deb_root}" "${out_dir}/${deb_name}.deb"

echo "Built:"
echo "  ${out_dir}/${tar_name}.tar.gz"
echo "  ${out_dir}/${deb_name}.deb"
