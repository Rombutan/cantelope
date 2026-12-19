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
      ...
    }:
    let
      eachSystem =
        systems: f:
        let
          # Merge together the outputs for all systems.
          op =
            attrs: system:
            let
              ret = f system;
              op =
                attrs: key:
                attrs
                // {
                  ${key} = (attrs.${key} or { }) // {
                    ${system} = ret.${key};
                  };
                };
            in
            builtins.foldl' op attrs (builtins.attrNames ret);
        in
        builtins.foldl' op { } systems;

      eachDefaultSystem = eachSystem [
        "aarch64-linux"
        "x86_64-linux"
      ];
    in
    eachDefaultSystem (
      system:
      let
        pkgs = nixpkgs.legacyPackages.${system};
        inherit (pkgs) lib;
        craneLib = crane.mkLib pkgs;
        unfilteredRoot = ./.;
        rootFileset = lib.fileset.unions [
          (craneLib.fileset.commonCargoSources unfilteredRoot)
          (lib.fileset.maybeMissing ./assets)
          (lib.fileset.fileFilter (file: file.hasExt "dbc") unfilteredRoot)
        ];
        src = lib.fileset.toSource {
          root = unfilteredRoot;
          fileset = lib.fileset.difference rootFileset (lib.fileset.maybeMissing ./example-configs); #exclude example config tomls that would be found by commonCargoSources
        };
      in
      {
        packages.default = craneLib.buildPackage {
          src = src;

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
