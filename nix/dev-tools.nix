{ pkgs }:
with pkgs;
[
  actionlint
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
