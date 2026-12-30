{
  inputs = {
    nixpkgs.url = "github:nixos/nixpkgs/nixos-unstable";
    crane.url = "github:ipetkov/crane";
    flake-parts.url = "github:hercules-ci/flake-parts";
  };

  outputs =
    inputs@{
      self,
      crane,
      flake-parts,
      ...
    }:
    flake-parts.lib.mkFlake { inherit inputs; } {
      systems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      imports = [ inputs.flake-parts.flakeModules.easyOverlay ];
      perSystem =
        {
          pkgs,
          self',
          config,
          ...
        }:
        {
          packages.cantelope = pkgs.callPackage ./package.nix {
            crane = crane;
          };
          packages.default = self'.packages.cantelope;
          overlayAttrs = {
            inherit (config.packages) cantelope;
          };
          devShells.default = pkgs.mkShell {
            buildInputs = with pkgs; [
              fontconfig
              freetype
              expat
              freetype.dev
              libGL
              cargo
              rustc
              rustPlatform.bindgenHook
              clippy
              pkg-config
              wayland
              libxkbcommon
              zenity
            ];
          };
        };

      # flake = {
      #   nixosModules.default = {

      #   };
      # };
    };
  # );
}
