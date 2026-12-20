{ pkgs }:
with pkgs;
[
  actionlint
  cargo-deny
  cargo-dist
  curl
  fd
  git
  (callPackage ./mille.nix { })
  mise
  nixfmt
  nu-lint
  nufmt
  ruff
  statix
  taplo
  yamlfmt
  yamllint
]
