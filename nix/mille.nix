{
  stdenvNoCC,
  fetchurl,
  autoPatchelfHook,
  stdenv,
}:

stdenvNoCC.mkDerivation (finalAttrs: {
  pname = "mille";
  version = "0.0.14";
  src = fetchurl {
    url = "https://github.com/makinzm/mille/releases/download/v${finalAttrs.version}/mille-${finalAttrs.version}-x86_64-unknown-linux-gnu.tar.gz";
    hash = "sha256-NvGq8sTAiAog9LszVSDFu/aUE3FcLOpCcBdwV0ADQGw=";
  };
  licenseFile = fetchurl {
    url = "https://raw.githubusercontent.com/makinzm/mille/2c4d6b9a88587629af95471ed95b3e59c3326fdf/LICENSE";
    hash = "sha256-XuXOudRTy4nxHBokQFR3dFbWYgGNS4bQbtvk1aU7iok=";
  };
  nativeBuildInputs = [ autoPatchelfHook ];
  buildInputs = [ stdenv.cc.cc.lib ];
  sourceRoot = ".";
  dontBuild = true;
  installPhase = ''
    install -Dm755 mille "$out/bin/mille"
    install -Dm644 "$licenseFile" "$out/share/licenses/mille/LICENSE"
  '';
  doInstallCheck = true;
  installCheckPhase = ''
    "$out/bin/mille" --version | grep -Fx "mille $version"
  '';
  meta.platforms = [ "x86_64-linux" ];
})
