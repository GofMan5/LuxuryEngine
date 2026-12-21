#!/usr/bin/env bash
# Linux release packager for disposable runners; mirrors package-player.ps1.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
out=${1:?output directory is required}
collect=${2:-false}
walk3d=${3:-false}
notices=${4:-false}
case "$collect" in true|false) ;; *) echo 'Collect argument must be true or false' >&2; exit 2;; esac
case "$walk3d" in true|false) ;; *) echo 'Walk3D argument must be true or false' >&2; exit 2;; esac
case "$notices" in true|false) ;; *) echo 'Notices argument must be true or false' >&2; exit 2;; esac
case "$out" in /*) ;; *) out="$PWD/$out";; esac
if [[ -e "$out" || -L "$out" || -e "$out.tar.gz" || -L "$out.tar.gz" ]]; then echo 'package destination or archive already exists' >&2; exit 2; fi
# Dependency preparation belongs to the runner. Build from the checkout even
# when the caller chooses an output path relative to another directory.
(cd "$root" && cargo build --offline --locked -p luxury-player --profile release)
mkdir -p -- "$(dirname "$out")"
mkdir -- "$out"
mkdir -- "$out/assets"
install -m 0755 -- "$root/target/release/luxury-player" "$out/luxury-player"
install -m 0644 -- "$root/assets/clear-color.txt" "$out/assets/clear-color.txt"
cat > "$out/README.txt" <<'EOF'
LuxuryEngine M1 DEVELOPMENT PACKAGE - Linux only.
DEV ONLY. NO LICENSE GRANT. Not a public release or redistribution permission.
Run ./luxury-player or ./luxury-player --smoke --backend vulkan.
Keep assets/clear-color.txt beside the executable; content is never loaded from CWD.
Requires a working Vulkan driver. No automatic installation or network use.
EOF
if [[ "$collect" == true ]]; then
  mkdir -p -- "$out/samples/collect-project"
  install -m 0644 -- "$root/samples/collect-project/"{luxury.project.json,main.scene.json,checker.png} "$out/samples/collect-project/"
fi
if [[ "$walk3d" == true ]]; then
  mkdir -p -- "$out/samples/gltf-walk-project/assets"
  install -m 0644 -- "$root/samples/gltf-walk-project/"{luxury.project.json,main.scene.json} "$out/samples/gltf-walk-project/"
  install -m 0644 -- "$root/samples/gltf-walk-project/assets/"{triangle.gltf,triangle.bin,walk.gltf,walk.bin,color.png} "$out/samples/gltf-walk-project/assets/"
fi
if [[ "$notices" == true ]]; then
  install -m 0644 -- "$root/docs/architecture/THIRD_PARTY_NOTICES.md" "$out/THIRD_PARTY_NOTICES.md"
fi
python3 - "$root" "$out" "$collect" "$walk3d" "$notices" <<'PY'
import hashlib,json,os,sys
root,out,collect,walk3d,notices=sys.argv[1:6]
files=['luxury-player','assets/clear-color.txt','README.txt']
if collect == 'true': files += [f'samples/collect-project/{n}' for n in ('luxury.project.json','main.scene.json','checker.png')]
if walk3d == 'true': files += ['samples/gltf-walk-project/luxury.project.json','samples/gltf-walk-project/main.scene.json','samples/gltf-walk-project/assets/triangle.gltf','samples/gltf-walk-project/assets/triangle.bin','samples/gltf-walk-project/assets/walk.gltf','samples/gltf-walk-project/assets/walk.bin','samples/gltf-walk-project/assets/color.png']
if notices == 'true': files.append('THIRD_PARTY_NOTICES.md')
rows=[]
for rel in files:
 p=os.path.join(out,rel)
 rows.append({'path':rel,'bytes':os.path.getsize(p),'sha256':hashlib.sha256(open(p,'rb').read()).hexdigest()})
lock=hashlib.sha256(open(os.path.join(root,'Cargo.lock'),'rb').read()).hexdigest()
json.dump({'schema':'luxury-dev-package-v1','platform':'linux','profile':'release','cargo_lock_sha256':lock,'files':rows},open(os.path.join(out,'manifest.json'),'w'),indent=2)
PY
archive="$out.tar.gz"
tar --force-local -czf "$archive" -C "$(dirname "$out")" "$(basename "$out")"
printf 'PackageDirectory=%s\nArchivePath=%s\n' "$out" "$archive"
