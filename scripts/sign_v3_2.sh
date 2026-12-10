#!/usr/bin/env bash
set -euo pipefail

if [ "$#" -lt 2 ]; then
  echo "Usage: $0 <input.apk> <output-signed.apk>" >&2
  exit 1
fi

INPUT_APK="$1"
OUTPUT_APK="$2"
BUILD_TOOLS_DIR="${ANDROID_BUILD_TOOLS_DIR:-${ANDROID_HOME}/build-tools/37.0.0}"
ZIPALIGN="${BUILD_TOOLS_DIR}/zipalign"
APKSIGNER="${BUILD_TOOLS_DIR}/apksigner"

if [ ! -x "$ZIPALIGN" ] || [ ! -x "$APKSIGNER" ]; then
  echo "ERROR: Android 17 build-tools (37.0.0) not found in ${BUILD_TOOLS_DIR}" >&2
  ls -la "${ANDROID_HOME}/build-tools" || true
  exit 1
fi

WORK_DIR="$(mktemp -d)"
trap 'rm -rf "$WORK_DIR"' EXIT

# Strip any existing debug signature entries before zipalign + v3.2 signing
UNSIGNED_APK="${WORK_DIR}/unsigned.apk"
ALIGNED_APK="${WORK_DIR}/aligned.apk"
cp "$INPUT_APK" "$UNSIGNED_APK"
zip -d "$UNSIGNED_APK" "META-INF/*.SF" "META-INF/*.RSA" "META-INF/*.DSA" "META-INF/*.EC" "META-INF/MANIFEST.MF" >/dev/null 2>&1 || true

# 16 KB page alignment for Android 15-17 native libraries
"$ZIPALIGN" -P 16 -f -v 4 "$UNSIGNED_APK" "$ALIGNED_APK" >/dev/null

KEYSTORE="${WORK_DIR}/release.jks"
CLASSICAL_LINEAGE="${WORK_DIR}/classical-lineage.bin"
PQC_LINEAGE="${WORK_DIR}/pqc-lineage.bin"

KS_PASS="${KEYSTORE_PASS:-txy-cvm-v32-ephemeral}"
LEGACY_ALIAS="${LEGACY_KEY_ALIAS:-legacy-classical}"
HYBRID_CLASSICAL_ALIAS="${HYBRID_CLASSICAL_KEY_ALIAS:-hybrid-classical}"
HYBRID_PQC_ALIAS="${HYBRID_PQC_KEY_ALIAS:-hybrid-pqc}"

if [ -n "${KEYSTORE_B64:-}" ] && [ -n "${CLASSICAL_LINEAGE_B64:-}" ] && [ -n "${PQC_LINEAGE_B64:-}" ]; then
  echo "Using persistent Android 17 v3.2 keystore and lineages from secrets..."
  printf '%s' "$KEYSTORE_B64" | base64 --decode > "$KEYSTORE"
  printf '%s' "$CLASSICAL_LINEAGE_B64" | base64 --decode > "$CLASSICAL_LINEAGE"
  printf '%s' "$PQC_LINEAGE_B64" | base64 --decode > "$PQC_LINEAGE"
else
  echo "Generating Android 17 v3.2 3-signer keystore (legacy RSA + hybrid RSA + hybrid ML-DSA-65)..."

  # 1) Traditional / Legacy classical signer (fallback for Android <= 16)
  keytool -genkeypair -noprompt \
    -keystore "$KEYSTORE" -storetype JKS \
    -storepass "$KS_PASS" -keypass "$KS_PASS" \
    -alias "$LEGACY_ALIAS" \
    -keyalg RSA -keysize 4096 -sigalg SHA256withRSA \
    -validity 10000 \
    -dname "CN=TXY CVM Manager Legacy,OU=Mobile,O=dawnSwS,C=US"

  # 2) Hybrid classical signer (new RSA key material for v3.2 hybrid block)
  keytool -genkeypair -noprompt \
    -keystore "$KEYSTORE" -storetype JKS \
    -storepass "$KS_PASS" -keypass "$KS_PASS" \
    -alias "$HYBRID_CLASSICAL_ALIAS" \
    -keyalg RSA -keysize 4096 -sigalg SHA256withRSA \
    -validity 10000 \
    -dname "CN=TXY CVM Manager Hybrid Classical,OU=Mobile,O=dawnSwS,C=US"

  # 3) Hybrid post-quantum signer (ML-DSA-65 for v3.2 hybrid block)
  keytool -genkeypair -noprompt \
    -keystore "$KEYSTORE" -storetype JKS \
    -storepass "$KS_PASS" -keypass "$KS_PASS" \
    -alias "$HYBRID_PQC_ALIAS" \
    -keyalg ML-DSA -groupname ML-DSA-65 \
    -validity 10000 \
    -dname "CN=TXY CVM Manager Hybrid PQC,OU=Mobile,O=dawnSwS,C=US"

  # Generate rotation lineages from legacy-classical -> hybrid-classical & hybrid-pqc
  "$APKSIGNER" rotate \
    --out "$CLASSICAL_LINEAGE" \
    --old-signer --ks "$KEYSTORE" --ks-pass "pass:$KS_PASS" --ks-key-alias "$LEGACY_ALIAS" --set-rollback true \
    --new-signer --ks "$KEYSTORE" --ks-pass "pass:$KS_PASS" --ks-key-alias "$HYBRID_CLASSICAL_ALIAS"

  "$APKSIGNER" rotate \
    --out "$PQC_LINEAGE" \
    --old-signer --ks "$KEYSTORE" --ks-pass "pass:$KS_PASS" --ks-key-alias "$LEGACY_ALIAS" --set-rollback true \
    --new-signer --ks "$KEYSTORE" --ks-pass "pass:$KS_PASS" --ks-key-alias "$HYBRID_PQC_ALIAS"
fi

mkdir -p "$(dirname "$OUTPUT_APK")"

echo "Signing APK with Android 17 APK Signature Scheme v3.2 (3 signers: legacy + hybrid classical + hybrid PQC)..."
"$APKSIGNER" sign \
  --ks "$KEYSTORE" --ks-pass "pass:$KS_PASS" --ks-key-alias "$LEGACY_ALIAS" \
  --next-signer \
  --ks "$KEYSTORE" --ks-pass "pass:$KS_PASS" --ks-key-alias "$HYBRID_CLASSICAL_ALIAS" \
  --signer-lineage "$CLASSICAL_LINEAGE" --hybrid-signer-role classical \
  --next-signer \
  --ks "$KEYSTORE" --ks-pass "pass:$KS_PASS" --ks-key-alias "$HYBRID_PQC_ALIAS" \
  --signer-lineage "$PQC_LINEAGE" --hybrid-signer-role pqc \
  --out "$OUTPUT_APK" \
  "$ALIGNED_APK"

echo "Verifying Android 17 v3.2 APK signatures..."
"$APKSIGNER" verify -v --print-certs "$OUTPUT_APK"
