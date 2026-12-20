{ pkgs }:
with pkgs;
[
  cargo-deny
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
