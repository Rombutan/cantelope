{ pkgs, crane, features ? ["socket" "plot"] }:

let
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
    fileset = lib.fileset.difference rootFileset (lib.fileset.maybeMissing ./example-configs); # exclude example config tomls that would be found by commonCargoSources
  };
  featuresEmpty = ((builtins.length features) == 0);
in

craneLib.buildPackage {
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

  cargoExtraArgs = "${lib.strings.optionalString (featuresEmpty==false) "--features="}${lib.strings.concatStringsSep "," features} --bin=cantelope";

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
}
