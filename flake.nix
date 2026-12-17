{
  inputs = {
    nixpkgs.url = "https://channels.nixos.org/nixpkgs-unstable/nixexprs.tar.zst";
    crane.url = "github:ipetkov/crane";
    flake-utils.url = "github:numtide/flake-utils";
  };

  outputs =
    {
      self,
      nixpkgs,
      crane,
      flake-utils,
      ...
    }:
    flake-utils.lib.eachDefaultSystem (
      system:
      let
        pkgs = nixpkgs.legacyPackages.${system};
        inherit (pkgs) lib;
        craneLib = crane.mkLib pkgs;
      in
      {
        packages.default = craneLib.buildPackage {
          src = ./.;

          # Add extra inputs here or any other derivation settings
          # doCheck = true;
          buildInputs = with pkgs; [
            fontconfig
            freetype
            expat
            freetype.dev
            libGL
            pkg-config
            wayland
            libxkbcommon
          ];

          cargoExtraArgs = "--features=plot,socket --bin=cantelope";

          postInstall = ''
            wrapProgram $out/bin/cantelope \
              --prefix LD_LIBRARY_PATH : ${
                lib.makeLibraryPath [
                  pkgs.wayland
                  pkgs.libxkbcommon
                  pkgs.vulkan-loader
                ]
              }
          '';
          nativeBuildInputs = [ pkgs.makeWrapper ];
        };
      }
    );
}
