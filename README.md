# Cantelope
Existing tools like Busmaster, Can++, and SavvyCan emphasize debugging and reverse engineering CAN busses. This is a reasonably effecient, simple to use tool for handling CAN data in conjunction with already working DBC files which is focussed on the data, not the bus itself.

Cantelope uses arrow internally and primarily outputs `.parquet` files, which are effecient for data typically transmitted over CAN and are easily handled by data science tools like python pandas/polars as well as database engines like duckdb.

This is a rust project built with arrow-rs, iced-rs, dbc-rs, and various other libraries.

![](demo.png)

## Usage
Example:
```
./cantelope --dbc fs.dbc --candump realdata.log --cache-ms 10 --output testi.parquet
```
You can also use `--socket` instead of `--candump`.

If you don't pass `--output`, cantelope won't store values. This is useful for using the live plotting function. Memory usage should be <100mb under this circumstance.

`--candump` expects line seperated frames in the following format `(time in seconds) interface id_in_hex#data_in_hex` Ex:
```
(1759876075.171400) can0 288#8A2C642B00000000
```
You can produce these with `candump -ta -n 0 can0` for stdout output or `candump -L` for log file output.

Ommiting file arguments will usually cause a gui file selection prompt. See below.

## Remote mode
You can add `--remote ip:port` and to connect to a TCP server.

Conveniently available is the sender binary which transmits packets in the appropriate format. Ex:
```
./sender vcan0 2129"
```

## Full arguments list
- `--dbc | -d` specifies the dbc file to use for parsing, if not provided, cantelope will try to call system gui for file selection. Behavior on systems without gui unknown.
- Input Argument
  - If no input argument is provided, cantelope will default to candump mode and try to call system gui for file selection.
  -  `--candump | -f` tells cantelope to use a file for input. File must be specified.
  - `--socket | -s` tells cantelope to use a (specified) socketcan interface for input. If `--features socket` was not built, cantelope will panic.
  - `--parquet | -q` loads a parquet file written by cantelope (same columns as the DBC) straight into the store, skipping the data loop. Useful for plotting a past recording.
  - `--tcp` tells cantelope to establish a tcp connection at specififed `ip:port`. Intended for use with sender and relay binaries.
  - `--udp` is not currently implemented. Behavior unknown.
- `--output | -o` tells cantelope to store data and ultimately output a parquet file with the specified name. Data is limited to memory size for now.
  - `--cache-ms | -c` will set the minimum time interval of rows outputted to parquet. Highly recommended.
- GUI
  - Each `--plot | -p` argument will enable and add a plot to the plotting window. Specify which signals to put on the plot by comma (but not space) seperating their names.
  - A `--regrens | -rg` argument (only provide one!) will add each comma seperated inequality to the regrens row. The "true" state of the inequality is mapped to green.
- `--emit-config` tells cantelope to output a `.toml` with the arguments you've provided. If you provide a file name, it will use it. If you do not provide a file name, cantelope will try to call system gui for file selection. You can load a config file instead of passing arguments by passing exactly zero arguments, in which case cantelope will call the system gui to select a file. Emit config always happens after parsing all arguments, so no matter where you pass it, the config file written will represent the final state after all arguments are handled.
- `--config` is used to pass a config file or force the file picker prompt if no file argument i sprovided. The config file path is stored and is shared with `--emit-config`, so a subsequent call to `--emit-config` will use the original path, unless `--emit-config` is given a path. Also, you can add arguments after `--config` to ovveride the config file. You can use this to kinda sorta edit config files if you want, but it's yaml, so just use a text editor.

## Build notes
- If you're on linux, build with `--features socket` so you can use SocketCan interfaces.
- Building with `--features end_data_on_close` will make it so that when the main window is closed, the data processing thread exits. This is handy on a telemetry client which isn't being relied on to save the data, so you don't end up with zombie processes.
- If you wanna cross compile for windows, use cross.

## Installation with nix
Cantelope can be installed through nix flakes on x86_64-linux or aarch64-linux. To install, add the github repository to your flake inputs:

```nix
# flake.nix
{
  inputs = {
    cantelope = {
      url = "github:Rombutan/cantelope";
    };
  };
}
  
```
Then add the following into your nix configuration to install on NixOS:

```nix
#configuration.nix
{pkgs, inputs, ...}: {
  nixpkgs.overlays = [inputs.cantelope.overlays.default];

  environment.systemPackages = [
    pkgs.cantelope
  ];

  nix.settings = {
    substituters = ["https://cantelope.cachix.org"];
    trusted-public-keys = ["cantelope.cachix.org-1:WNHwSJSlvVOUry4oFeUJKt/MdDjVQikXk2OgC6+7Yik="];
  };

}
```

This adds cantelope's nixpkgs overlay, making it available as part of pkgs, and also adds the binary cache to avoid uneccessarily building from source.

For more information about how to set up the nixpkgs overlay to install on a non-NixOS system, see the [NixOS wiki article on overlays](https://wiki.nixos.org/wiki/Overlays), and to
see how to add the binary cache on a non-NixOS system, see [this wiki article](https://wiki.nixos.org/wiki/Binary_Cache#Using_a_binary_cache_on_non-NixOS_installations).

NOTE: When you add cantelope and its binary cache to your config for the first time, nix won't pick up the binary cache right away
and will try to build from source. To avoid this, run your usual nixos rebuild command with the flags `--option extra-substituters "https://cantelope.cachix.org"`
and `--option extra-trusted-public-keys "cantelope.cachix.org-1:WNHwSJSlvVOUry4oFeUJKt/MdDjVQikXk2OgC6+7Yik="` so that nix picks up the cache:
```sh
sudo nixos-rebuild switch --flake . \
  --option extra-trusted-public-keys "cantelope.cachix.org-1:WNHwSJSlvVOUry4oFeUJKt/MdDjVQikXk2OgC6+7Yik=" \
  --option extra-substituters "https://cantelope.cachix.org"
```

You only need to use these options the first time you add the cantelope binary cache to your config; subsequent builds will check the cache automatically and you
can rebuild your config as normal. 

### Overriding feature flags and built binaries on nix
By default, the nix package for Cantelope will build only the `cantelope` binary with the default feature flags enabled. To change which feature flags are enabled, you can
override the `features` attribute:

```nix
  environment.systemPackages = [
    (pkgs.cantelope.override {features = ["plot" "socket" "end_data_on_close"];})
    ];
```

Similarly, to enable building other binaries such as the sender or relay, override the `bin` attribute:

```nix
  environment.systemPackages = [
    (pkgs.cantelope.override {bin = ["cantelope" "relay"];}) # will build both the base cantelope app and the relay program
    ];
```

To see all available feature flags, check the `[features]` section of `Cargo.toml`

Note that some feature/bin configurations may not be cached and thus will be automatically built from source by nix. 

# Features Plot
- [x] Refactor to remove rwlocked args struct (removing live plot/regren reconfiguration)
- [ ] ~~Get entire program onto tokio instead of multi-thread+tokio~~
- [x] Refactor plotter core to read from column arrays instead of coppying
- [x] Allow panning in plot
- [ ] Horizontal shared crosshair
- [ ] Horizontal shared drag to zoom
- [ ] Change time_ms to a special column and change units to seconds
- [ ] Much more effecient+organized struct for tracking columns
- [ ] Improved GUI style and configurability
  - [ ] Add tree-like signal viewer widget configurable to "/" or a node
  - [ ] Seperate ui configuration toml, otherwise start with blank
  - [ ] Signals can be conveniently added by tree viewer
- [ ] Generalize input interface from CAN... maintain configurability via TOML files
  - [ ] Develop generalized "input" struct, which can be extended(?) for other interfaces... async pls
- [ ] Configuration helper cli/tui for dashboard setup and input defs
- [ ] Refactor configuration, args, plot to have named visualization tabs
  - [ ] Make red regrens indicated across tabs
- [ ] Implement dirs or similar for storing dbcs and dashboard configs where they can be accessed directory agnostically
- [ ] Add triggers for finding events
  - [ ] allow special plots which show the latest trigger event
  - [ ] a special thin plot for just showing color coded trigger events, with jump functionality
