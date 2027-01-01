{
  description = "scrinium-bib – Rust and SQLite development for the desktop reference manager";

  inputs = {
    nixpkgs.url = "tarball+https://codeload.github.com/NixOS/nixpkgs/tar.gz/2786a2a72088ecf32aea5b3ec52099e6a7cff78f";
    rust-overlay = {
      url = "tarball+https://codeload.github.com/oxalica/rust-overlay/tar.gz/61811966f23788444354669db4eaaa843e5a45fb";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    { nixpkgs, rust-overlay, ... }:
    let
      system = "x86_64-linux";
      pkgs = import nixpkgs {
        inherit system;
        overlays = [ rust-overlay.overlays.default ];
      };
      rust = pkgs.rust-bin.fromRustupToolchainFile ./rust-toolchain.toml;
      cargoBylaw = pkgs.callPackage ./nix/cargo-bylaw.nix {
        rustPlatform = pkgs.makeRustPlatform {
          cargo = rust;
          rustc = rust;
        };
      };
      crossRust = rust.override {
        targets = [
          "x86_64-unknown-linux-musl"
          "x86_64-pc-windows-gnu"
        ];
      };
      musl = pkgs.pkgsCross.musl64.stdenv.cc;
      win = pkgs.pkgsCross.mingw-msvcrt-x86_64;
      tools = import ./nix/dev-tools.nix { inherit pkgs; };
      nativeBuildInputs = [
        rust
        pkgs.cargo-nextest
        pkgs.pkg-config
        pkgs.python3
        pkgs.sqlite.bin
        pkgs.nushell
      ];
      buildInputs = [ pkgs.sqlite ];
      desktopLibs = with pkgs; [
        fontconfig
        libglvnd
        libxcb
        libxkbcommon
        vulkan-loader
        wayland
      ];
      fonts = pkgs.makeFontsConf { fontDirectories = [ pkgs.biz-ud-gothic ]; };
      vulkanDrivers = "${pkgs.mesa}/share/vulkan/icd.d";
      dzn = "${vulkanDrivers}/dzn_icd.x86_64.json";
      lavapipe = "${vulkanDrivers}/lvp_icd.x86_64.json";
      common = {
        inherit nativeBuildInputs buildInputs;
        packages = tools;
        RUST_SRC_PATH = "${rust}/lib/rustlib/src/rust/library";
        SCRINIUM_PROFILE = "default";
        shellHook = ''
          if [[ $- == *i* && -t 2 && -z ''${DIRENV_IN_ENVRC:-} ]]; then
            nu --no-config-file ${./scripts/dev/welcome.nu} >&2 || true
          fi
        '';
      };
    in
    {
      packages.${system}.cargo-bylaw = cargoBylaw;
      devShells.${system} = {
        default = pkgs.mkShell common;
        cross = pkgs.mkShell (
          common
          // {
            SCRINIUM_PROFILE = "cross";
            nativeBuildInputs = [ crossRust ] ++ pkgs.lib.remove rust nativeBuildInputs;
            buildInputs = buildInputs ++ desktopLibs;
            packages = tools ++ [
              pkgs.bison
              pkgs.meson
              pkgs.ninja
              pkgs.mold
              pkgs.nsis
              pkgs.unzip
              pkgs.vkd3d
              # windres invokes the prefixed GCC by name when embedding GPUI's manifest.
              win.stdenv.cc
            ];
            # Compile bundled SQLite for each target, keeping the host compiler for build scripts.
            CC_x86_64_unknown_linux_musl = "${musl}/bin/x86_64-unknown-linux-musl-gcc";
            AR_x86_64_unknown_linux_musl = "${musl.bintools}/bin/x86_64-unknown-linux-musl-ar";
            CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER = "${pkgs.mold-unwrapped}/bin/ld.mold";
            CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_RUSTFLAGS = "-C linker-flavor=ld -C link-self-contained=yes -C target-feature=+crt-static";
            CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS = "-C linker-features=-lld -C link-arg=-fuse-ld=mold";
            CC_x86_64_pc_windows_gnu = "${win.stdenv.cc}/bin/x86_64-w64-mingw32-gcc";
            AR_x86_64_pc_windows_gnu = "${win.stdenv.cc.bintools}/bin/x86_64-w64-mingw32-ar";
            CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER = "${win.stdenv.cc}/bin/x86_64-w64-mingw32-gcc";
            CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS = "-C link-arg=-static -L native=${win.windows.pthreads}/lib";
          }
        );
        desktop = pkgs.mkShell (
          common
          // {
            buildInputs = buildInputs ++ desktopLibs;
            nativeBuildInputs = [
              (pkgs.python3.withPackages (ps: [ ps.numpy ]))
            ]
            ++ pkgs.lib.remove pkgs.python3 nativeBuildInputs;
            packages = tools ++ [
              cargoBylaw
              pkgs.dwm
              pkgs.fontconfig.bin
              pkgs.imagemagick
              pkgs.mesa-demos
              pkgs.vulkan-tools
              pkgs.xclip
              pkgs.xdotool
              pkgs.xprop
              pkgs.xvfb-run
            ];
            FONTCONFIG_FILE = fonts;
            SCRINIUM_TEST_VULKAN = lavapipe;
            SCRINIUM_PROFILE = "desktop";
            # GPUI's Linux backends load libraries by name at runtime.
            shellHook = common.shellHook + ''
              export LD_LIBRARY_PATH="${pkgs.lib.makeLibraryPath desktopLibs}''${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
              # Use Nix Mesa with the Windows host's D3D12 bridge under WSLg.
              if [[ -e /usr/lib/wsl/lib/libdxcore.so ]]; then
                export LD_LIBRARY_PATH="$LD_LIBRARY_PATH:/usr/lib/wsl/lib:${pkgs.mesa}/lib"
                export __EGL_VENDOR_LIBRARY_DIRS="''${__EGL_VENDOR_LIBRARY_DIRS:-${pkgs.mesa}/share/glvnd/egl_vendor.d}"
                if [[ -z "''${VK_DRIVER_FILES:-}''${VK_ICD_FILENAMES:-}''${VK_ADD_DRIVER_FILES:-}" ]]; then
                  export VK_DRIVER_FILES="${dzn}:${lavapipe}"
                fi
              fi
            '';
          }
        );
      };

      checks.${system}.setup =
        pkgs.runCommand "scrinium-bib-setup"
          {
            nativeBuildInputs = nativeBuildInputs ++ [ pkgs.fontconfig.bin ];
            buildInputs = buildInputs ++ desktopLibs;
            FONTCONFIG_FILE = fonts;
          }
          ''
            export HOME="$TMPDIR"
            nu --no-config-file ${./scripts/dev/check-setup.nu} --desktop
            test -r "${dzn}"
            test -r "${lavapipe}"
            touch "$out"
          '';

      formatter.${system} = pkgs.nixfmt;
    };
}
