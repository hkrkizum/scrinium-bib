{ pkgs }:
with pkgs;
[
  cargo-deny
  curl
  fd
  git
  (callPackage ./mille.nix { })
  mise
  nixfmt
  nu-lint
  nufmt
  statix
  taplo
  yamlfmt
  yamllint
]
