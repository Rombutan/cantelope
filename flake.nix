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
        { pkgs, self', config, ... }:
        {
          packages.cantelope = pkgs.callPackage ./package.nix {
            # inherit pkgs;
            crane = crane;
            # features = ["socket" "plot"];
          };
          packages.default = self'.packages.cantelope;
          overlayAttrs = {
            inherit (config.packages) cantelope;
          };
        };

      # flake = {
      #   nixosModules.default = {

      #   };
      # };
    };
  # );
}
