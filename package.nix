{
  pkgs,
  crane,
  features ? [ "default" ],
  bin ? [ "cantelope" ],
}:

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
    zenity
    xdg-desktop-portal-gtk
  ];

  cargoExtraArgs = "--features=${lib.strings.concatStringsSep "," features} --bin=${lib.strings.concatStringsSep "," bin}";

  postInstall = ''
    wrapProgram $out/bin/cantelope \
      --prefix LD_LIBRARY_PATH : ${
        lib.makeLibraryPath (
          with pkgs;
          [
            wayland
            libxkbcommon
            vulkan-loader
            zenity
            xdg-desktop-portal-gtk
            dbus
            gtk3
            glib
            gdk-pixbuf
          ]
        )
      } \
      --prefix XDG_RUNTIME_DIR : "/run/user/$(id -u)"

    installShellCompletion --cmd cantelope \
      --bash <($out/bin/cantelope --generate-shell-completions bash) \
      --fish <($out/bin/cantelope --generate-shell-completions fish) \
      --zsh <($out/bin/cantelope --generate-shell-completions zsh)
  '';
  nativeBuildInputs = with pkgs; [ makeWrapper installShellFiles ];
}
