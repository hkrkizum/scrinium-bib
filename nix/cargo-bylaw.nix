{
  lib,
  rustPlatform,
  fetchurl,
}:

rustPlatform.buildRustPackage (finalAttrs: {
  pname = "cargo-bylaw";
  version = "0.1.1";

  src = fetchurl {
    name = "cargo-bylaw-${finalAttrs.version}.tar.gz";
    url = "https://codeload.github.com/danielgerlag/cargo-bylaw/tar.gz/refs/tags/v${finalAttrs.version}";
    hash = "sha256-pNr9c8lQC+o7sfsG96HmXitjUtg0rTJKKG50GHLSlhI=";
  };
  cargoHash = "sha256-oXrhYJhEkz6+7r8lJ70CnbPc9c0SZ4G4ZwLbSCRhhHs=";
  cargoBuildFlags = [
    "-p"
    "cargo-bylaw"
  ];
  cargoTestFlags = [
    "-p"
    "bylaw-core"
    "-p"
    "bylaw-config"
  ];
  # Keep the rust-analyzer build small while optimizing resolution on the GUI.
  env = {
    CARGO_PROFILE_RELEASE_CODEGEN_UNITS = "64";
    CARGO_PROFILE_RELEASE_OPT_LEVEL = "1";
  };
  doInstallCheck = true;
  installCheckPhase = ''
    "$out/bin/cargo-bylaw" --version | grep -Fx "cargo-bylaw $version"
  '';
  meta = {
    description = "Enforce Rust architecture rules using rust-analyzer";
    homepage = "https://github.com/danielgerlag/cargo-bylaw";
    license = lib.licenses.mit;
    mainProgram = "cargo-bylaw";
    platforms = [ "x86_64-linux" ];
  };
})
