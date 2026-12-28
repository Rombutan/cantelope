use clap::{CommandFactory, Parser, ValueEnum};
use clap_complete::{Shell, generate};
use serde::{Deserialize, Serialize};
use std::{env, fs, io};

use rfd::FileDialog;

#[derive(Default, Serialize, Deserialize, Clone, PartialEq, Eq)]
pub enum CanDataInput {
    #[default]
    File,
    Socket,
    Peak,
    Parquet,
    TcpRemote,
    UdpRemote,
}

#[derive(Default, Serialize, Deserialize, Clone, PartialEq, Eq, ValueEnum)]
pub enum SelectedTheme {
    #[default]
    System,
    Light,
    Dark,
}

///A data-focused tool for working with CAN
#[derive(Parser, Default)]
#[command(version, about, long_about = None)]
#[command(next_line_help = true)]
pub struct Cli {
    ///path to DBC file to decode CAN messages. If not provided, an OS file picker window will open at runtime to choose a DBC file.
    #[arg(short, long)]
    dbc: Option<String>,

    #[command(flatten)]
    inputsource: CliInput,

    ///Will instantiate and execute a class from that file on each row, and make that output available to plotting subsystem.
    #[arg(long, value_name = "file.py")]
    python: Option<String>,

    ///Write data output to a parquet file at the specified path
    #[arg(long, short, value_name = "file.parquet")]
    output: Option<String>,

    ///Sets minimum time between rows to n milliseconds, where n is an integer
    #[arg(long = "cache-ms", short = 'c', value_name = "n")]
    cache_ms: Option<f64>,

    ///Output all recieved frames on selected socketcan interface
    #[cfg(feature = "socket")]
    #[arg(long, value_name = "socket")]
    socketout: Option<String>,

    #[cfg(feature = "plot")]
    ///Adds a plot to the plotting window with n signals specified in a comma-separated list. Pass multiple --plot arguments to add multiple plots to the window, each with their own list of signals
    #[arg(long, short, value_name = "SIG0,SIG1,...SIG[n]")]
    plot: Option<Vec<String>>,

    #[cfg(feature = "plot")]
    ///Enables regrens row. Pass a comma-separated list of inequalities, using ']' and '[' in place of '>' and '<' to avoid shell parsing issues
    #[arg(long, short, value_name = "SIG0[VAL0,SIG1]VAL1...")]
    regrens: Option<String>,

    #[cfg(feature = "plot")]
    ///Whether to use light or dark mode for the plotting window, or use the systemwide OS setting. Defaults to "system"
    #[arg(long, value_enum)]
    theme: Option<SelectedTheme>,

    ///If enabled, create a `.toml` file with the full configuration (from config file and CLI overrides) provided. If this flag is set without providing a location to save to, a file picker will prompt for the save location.
    #[arg(long="emit-config", value_name="file.toml",require_equals=true,default_missing_value="",num_args=0..=1)]
    emit_config: Option<String>,

    ///Pass a config file to set all options with, or set this flag without passing a file path to prompt the OS file picker to choose a file graphically. Any additional command line flags will override what is set in the config file. If --emit-config is also set without a specified path, it will use the same path used for --config and overwrite it with any overrides set in the command line.
    #[arg(long, value_name="file.toml",require_equals=true,default_missing_value="",num_args=0..=1)]
    config: Option<String>,

    ///Generate script for shell autocomplete in a given shell ex. Bash, ZSH, PowerShell, etc
    #[arg(long = "generate-shell-completions", exclusive = true, value_enum)]
    generate_shell_completions: Option<Shell>,
}

#[derive(clap::Args, Default)]
#[group(multiple = false)]
struct CliInput {
    ///Take data from a candump file, expects format:`(time in seconds) interface 0xid#0xdata`. Default input mode if no other source specified
    #[arg(long, short = 'f', value_name = "file.log")]
    candump: Option<String>,

    ///Loads a previously written parquet file instead of a live/log input
    #[arg(long, short = 'q', value_name = "file.parquet")]
    parquet: Option<String>,

    ///Take data from a remote sender over TCP
    #[arg(long, value_name = "[ip]:[port]")]
    tcp: Option<String>,

    ///Take data from a remote sender over UDP
    #[arg(long, value_name = "[ip]:[port]")]
    udp: Option<String>,

    ///Read input from a socketcan interface
    #[cfg(feature = "socket")]
    #[arg(long, short, value_name = "socket")]
    socket: Option<String>,

    ///Read input from PEAK-CAN API, must be installed separately
    #[cfg(feature = "peak-can")]
    #[arg(long, value_name = "baudrate")]
    peak: Option<String>,
}

impl Cli {
    pub fn args_from_config(path: String) -> Args {
        let mut cli = Cli::default();
        cli.config = Some(path);
        cli.to_args()
    }
    pub fn to_args(self) -> Args {
        if let Some(sh) = self.generate_shell_completions {
            let mut cmd = Cli::command();
            generate(sh, &mut cmd, "cantelope", &mut io::stdout());
            std::process::exit(0);
        }

        let config_path: String;
        let mut initargs = match self.config {
            None => {
                config_path = String::from("");
                Args::default()
            }
            Some(path) => {
                config_path = if !path.is_empty() {
                    path
                } else {
                    get_file_path_string("config file", "cantelope_config", "toml")
                };
                toml::from_str(
                    &fs::read_to_string(&config_path).unwrap_or_exit("Could not read config file"),
                )
                .unwrap_or_exit(
                    "Could not parse config file. Check formatting and ensure it is valid TOML",
                )
            }
        };
        if let Some(path) = self.dbc {
            initargs.dbcfile = path;
        }

        //parsing the input source
        #[cfg(feature = "socket")]
        let so = self.inputsource.socket;

        #[cfg(not(feature = "socket"))]
        let so: Option<String> = None;

        #[cfg(feature = "peak-can")]
        let pk = self.inputsource.socket;

        #[cfg(not(feature = "peak-can"))]
        let pk: Option<String> = None;

        let (cd, pq, tc, ud) = (
            self.inputsource.candump,
            self.inputsource.parquet,
            self.inputsource.tcp,
            self.inputsource.udp,
        );

        (initargs.candatainput, initargs.input) = match (cd, pq, tc, ud, so, pk) {
            // (None, None, None, None, None, None) => (CanDataInput::File, String::from("")),
            (None, None, None, None, None, None) => (initargs.candatainput, initargs.input), //if no input source was specified by CLI flags, then keep the input specified in the config file (if there is one), if there's no config file then this'll be file input with an empty path which we'll prompt to pick later
            (Some(fname), None, None, None, None, None) => (CanDataInput::File, fname),
            (None, Some(fname), None, None, None, None) => (CanDataInput::Parquet, fname),
            (None, None, Some(ip), None, None, None) => (CanDataInput::TcpRemote, ip),
            (None, None, None, Some(ip), None, None) => (CanDataInput::UdpRemote, ip),
            (None, None, None, None, Some(socket), None) => (CanDataInput::Socket, socket),
            (None, None, None, None, None, Some(peak)) => (CanDataInput::Peak, peak),
            _ => unreachable!(), //clap should guarantee that no two of the above flags should be set at once
        };

        if initargs.candatainput == CanDataInput::File && initargs.input.is_empty() {
            initargs.input = get_file_path_string("candump file", "candump", "log");
        }
        //--

        if let Some(s) = self.python {
            initargs.python = s;
        }

        if let Some(s) = self.output {
            initargs.output = s;
        }

        if let Some(c) = self.cache_ms {
            initargs.cache_ms = c;
        }

        #[cfg(feature = "socket")]
        if let Some(s) = self.socketout {
            initargs.socketout = s;
        }

        #[cfg(feature = "plot")]
        if let Some(ls) = self.plot {
            for rawlist in &ls {
                let siglist: Vec<String> = rawlist.split(',').map(|st| st.to_string()).collect();
                initargs.plots.push(siglist);
            }
        }

        #[cfg(feature = "plot")]
        if let Some(rawregrens) = self.regrens {
            initargs.regrens = parse_regrens(rawregrens.as_str()).unwrap_or_else(|e| {
                eprintln!("Error parsing regrens: {}", e);
                vec![]
            });
            initargs.regrens_raw = rawregrens;
        }

        #[cfg(feature = "plot")]
        if let Some(th) = self.theme {
            initargs.theme_mode = th;
        }

        initargs.setup_aux_outputs();

        if let Some(emit) = self.emit_config {
            let emit_config_path = if emit.is_empty() {
                if config_path.is_empty() {
                    get_save_location_string("emitted config file", "cantelope_config", "toml")
                } else {
                    config_path
                }
            } else {
                emit
            };
            match toml::to_string(&initargs) {
                Ok(s) => {
                    fs::write(emit_config_path, s).unwrap_or_else(|e| {
                        eprintln!(
                            "ERROR: Failed to write emitted config file: {}",
                            e.to_string()
                        )
                    });
                    println!("Config succesfully written!")
                }
                Err(e) => eprintln!(
                    "ERROR: Failed to serialize arguments into config file: {}. No emitted config will be written",
                    e.to_string()
                ),
            }
            // fs::write(emit_config_path, toml::to_string(&initargs).unwrap()).unwrap();
        }

        initargs
    }
}

// pub fn unwrap_or_msg(msg: &str)

pub trait UnwrapExt<T> {
    fn unwrap_or_exit(self, msg: &str) -> T;
}

impl<T, E> UnwrapExt<T> for Result<T, E> {
    fn unwrap_or_exit(self, msg: &str) -> T {
        self.unwrap_or_else(|_| {
            eprintln!("ERROR: {}; ", msg);
            std::process::exit(1);
        })
    }
}

impl<T> UnwrapExt<T> for Option<T> {
    fn unwrap_or_exit(self, msg: &str) -> T {
        self.unwrap_or_else(|| {
            eprintln!("ERROR: {}", msg);
            std::process::exit(1);
        })
    }
}

pub fn get_file_path_string(picking: &str, default_file_name: &str, extension: &str) -> String {
    println!("No {} specified, please pick one:", picking);
    FileDialog::new()
        .add_filter(
            extension,
            &[
                extension.to_lowercase().as_str(),
                extension.to_uppercase().as_str(),
            ],
        )
        .set_title(format!("Choose {}", picking))
        .set_file_name(format!("{}.{}", default_file_name, extension))
        .pick_file()
        .unwrap_or_exit(format!("File picking failed for {}", picking).as_str())
        .into_string()
        .unwrap_or_exit(
            format!(
                "Specified file path for {} could not be decoded as valid UTF-8",
                picking
            )
            .as_str(),
        )
}

fn get_save_location_string(saving: &str, default_file_name: &str, extension: &str) -> String {
    println!(
        "No location specified for {}, choose where to save:",
        saving
    );
    FileDialog::new()
        .add_filter(
            extension,
            &[
                extension.to_lowercase().as_str(),
                extension.to_uppercase().as_str(),
            ],
        )
        .set_title(format!("Choose {}", saving))
        .set_file_name(format!("{}.{}", default_file_name, extension))
        .save_file()
        .unwrap_or_exit(format!("Picking save location failed for {}", saving).as_str())
        .into_string()
        .unwrap_or_exit(
            format!(
                "Specified file path for {} could not be decoded as valid UTF-8",
                saving
            )
            .as_str(),
        )
}

#[derive(Default, Serialize, Deserialize, Clone)]
pub struct Args {
    pub dbcfile: String,
    pub input: String,
    pub output: String,
    pub candatainput: CanDataInput,
    pub cache_ms: f64,
    pub aux_outputs: Vec<String>,
    pub plots: Vec<Vec<String>>,
    pub regrens: Vec<(String, bool, f64)>,
    pub regrens_raw: String,
    pub en_ipm: bool,
    pub en_aux: bool,
    pub python: String,
    pub socketout: String,
    pub peakbaudrate: String,
    pub theme_mode: SelectedTheme,
}

impl Args {
    pub fn setup_aux_outputs(&mut self) {
        for plot in &self.plots {
            for output in plot {
                if !self.aux_outputs.contains(&output) {
                    self.aux_outputs.push(output.clone());
                    self.en_aux = true;
                }
            }
        }

        if !self.regrens_raw.is_empty() {
            self.regrens =
                parse_regrens(self.regrens_raw.as_str()).expect("Could not parse regrens_raw");
        }

        for regren in &self.regrens {
            if !self.aux_outputs.contains(&regren.0) {
                self.aux_outputs.push(regren.0.clone());
                self.en_aux = true;
            }
        }
    }
}

pub fn parse_regrens(raw_val: &str) -> Result<Vec<(String, bool, f64)>, String> {
    let mut regrens: Vec<(String, bool, f64)> = [].to_vec();
    for item in raw_val.split(',') {
        // Find the operator and its type
        let (op_idx, is_greater) = if let Some(idx) = item.find(']') {
            (idx, true) // 1 for >
        } else if let Some(idx) = item.find('[') {
            (idx, false) // 0 for <
        } else {
            return Err("Incorrect Format".to_owned());
        };

        // Split based on the found index
        let name_str = &item[..op_idx];
        let threshold_str = &item[op_idx + 1..];

        let name = name_str.to_string();
        let threshold: f64 = threshold_str
            .parse()
            .map_err(|e: std::num::ParseFloatError| e.to_string())?;

        // Tuple is (String, bool, f64)
        // is_greater (bool) will be true (1) for > and false (0) for <
        regrens.push((name.clone(), is_greater, threshold));
    }

    Ok(regrens)
}

const HELP_MSG: &str = "cantelope [options]
Options:                        If no options, use file picker for config.
    --dbc | d file.dbc          Specifies dbc file for decoding.
                                If unprovided, use gui file picker.
  Input Options:                If none given, use candump and file picker.
    [--candump | -f file.log]   Specifies candump mode and file to use.
                                Expects format:
                                `(time in seconds) interface 0xid#0xdata`
                                which is the default of `candump -L`.
    [--parquet | -q file.parquet]
                                Loads a previously written parquet file
                                instead of live/log input.
    [--tcp ip:port]             Sets TCP client mode and server address.
    [--socket | -s can0]        Uses a socketcan interface for input,
                                only available if compiled with option.
    [--peak baudrate]           Uses system PEAK-CAN API. Must be installed
                                and feature must be enabled at compile time.
  Python:
    [--python file.py]          Will instantiate and execute a class from
                                that file on each row, and make that output
                                available to plotting subsystem.
  Output Options:
    [--output | -o f.parquet]   Enables output to provided parquet file.
    [--cache-ms | -c n]         Sets minimum time between rows. n is integer.
    [--socketout socket]        Enabled immediate output of all recieved frames
                                on provided socketcan interface. No windows.

  Plotting / GUI Options:
    [--plot.. | -p.. SIG1,SIG2] Enables plotting and adds a plot to the window
                                You can add as many plots as you can fit and
                                as many signals to a plot as you want.
    [--regrens | -rg SIG]13.5,..]
                                Enables regren row. You can add as many signals
                                to regren as you like. The inequality uses `[`
                                and `]` in place of `<` and `>` to avoid shell
                                issues. Comma seperate each inequality.
    --theme [light|dark|system]
                                Color scheme for the plot window to create, system
                                will use the systemwide theme defined by the OS.
                                Defaults to system if --theme is not specified.
  Config Options:
    [--emit-config [file.toml]] Will create a `.toml` file with the full
                                configuration provided. If you don't provide
                                a file, the gui file picker will be called.
    [--config [file.toml]]      Will set all settings to the provided (or chose)
                                config file, but continue parsing arguments,
                                so you can ovveride any values in the config
                                by adding arguments after this. This also sets
                                the config file path, so --emit-config after this
                                with no argument WILL OVERWRITE the config file
                                you passed here.
    ";

pub fn process_args() -> Args {
    let mut argsi = env::args().skip(1).peekable(); // skip program name
    let mut args = Args::default();
    args.en_ipm = false;
    args.en_aux = false;

    let mut emit_config = false;
    let mut emit_config_path: String = "".to_string();

    while let Some(arg) = argsi.next() {
        match arg.as_str() {
            "--dbc" | "-d" => {
                let value = argsi.next().expect("--dbc requires a value");
                args.dbcfile = value;
            }

            "--theme" => {
                let value = argsi.next().expect("--theme requires a value");
                args.theme_mode = match value.as_str() {
                    "light" => SelectedTheme::Light,
                    "dark" => SelectedTheme::Dark,
                    "system" => SelectedTheme::System,
                    _ => {
                        eprintln!("Unknown theme passed, using system");
                        SelectedTheme::System
                    }
                }
            }

            "--candump" | "-f" => {
                args.candatainput = CanDataInput::File;
                args.input = argsi
                    .next()
                    .expect("--tcp requires a value")
                    .parse()
                    .unwrap()
            }

            #[cfg(feature = "socket")]
            "--socket" | "-s" => {
                args.candatainput = CanDataInput::Socket;
                args.input = argsi
                    .next()
                    .expect("--socket requires a value")
                    .parse()
                    .unwrap()
            }

            #[cfg(not(feature = "socket"))]
            "--socket" => {
                panic!("Peak-Can feature disabled!")
            }

            #[cfg(feature = "peak-can")]
            "--peak" => {
                args.candatainput = CanDataInput::Peak;
                args.peakbaudrate = argsi
                    .next()
                    .expect("--peak requires a value")
                    .parse()
                    .unwrap()
            }

            #[cfg(not(feature = "peak-can"))]
            "--peak" => {
                panic!("Socketcan feature disabled!")
            }

            #[cfg(feature = "socket")]
            "--socketout" => {
                args.socketout = argsi
                    .next()
                    .expect("--tcp requires a value")
                    .parse()
                    .unwrap()
            }

            #[cfg(not(feature = "socket"))]
            "--socketout" | "-s" => {
                panic!("Socketcan feature disabled!")
            }

            "--parquet" | "-q" => {
                args.candatainput = CanDataInput::Parquet;
                args.input = argsi.next().expect("--parquet requires a value");
            }

            "--tcp" => {
                args.candatainput = CanDataInput::TcpRemote;
                args.input = argsi
                    .next()
                    .expect("--tcp requires a value")
                    .parse()
                    .unwrap()
            }

            "--udp" => {
                args.candatainput = CanDataInput::UdpRemote;
                args.input = argsi
                    .next()
                    .expect("--tcp requires a value")
                    .parse()
                    .unwrap()
            }

            "--cache-ms" | "-c" => {
                args.cache_ms = argsi
                    .next()
                    .expect("--cache-ms requires a value")
                    .parse()
                    .unwrap();
            }

            "--output" | "-o" => {
                args.output = argsi
                    .next()
                    .expect("--output requires a value")
                    .parse()
                    .unwrap();
                args.en_ipm = true;
            }

            "--python" => {
                args.python = argsi
                    .next()
                    .expect("--output requires a value")
                    .parse()
                    .unwrap();
            }

            "--plot" | "-p" => {
                let raw_val = argsi.next().expect("--plot requires a value");
                let list: Vec<String> = raw_val.split(',').map(|s| s.to_string()).collect();
                args.plots.push(list);
            }

            "--regrens" | "-rg" => {
                let raw_val = argsi
                    .next()
                    .expect("--regre requires at least one field and threshold");

                args.regrens = parse_regrens(raw_val.as_str()).unwrap();
                args.regrens_raw = raw_val;
            }
            "--config" => {
                let mut need_dialogue = true;

                if let Some(next) = argsi.peek() {
                    if !next.starts_with('-') {
                        let value = argsi.next().unwrap();
                        emit_config_path = value;
                        need_dialogue = false;
                    }
                }

                if need_dialogue {
                    let files = FileDialog::new()
                        .add_filter("toml", &["toml"])
                        .set_title("Choose Config File")
                        .set_file_name("Cantelope_Config.toml")
                        .pick_file();
                    emit_config_path = files
                        .as_ref()
                        .unwrap()
                        .as_path()
                        .to_str()
                        .unwrap()
                        .to_string();

                    let mut start_args: Args = toml::from_str(
                        &fs::read_to_string(
                            files
                                .expect("File picking failed")
                                .as_path()
                                .to_str()
                                .expect("Config path UTF-8 check failed?"),
                        )
                        .expect("Could not read file"),
                    )
                    .expect("Could not parse toml config file. Check formatting.");
                    start_args.setup_aux_outputs();
                    args = start_args;
                } else {
                    let mut start_args: Args = toml::from_str(
                        &fs::read_to_string(&emit_config_path).expect("Could not read file."),
                    )
                    .expect("Could not parse toml config file. Check formatting.");
                    start_args.setup_aux_outputs();
                    args = start_args;
                }
            }
            "--emit-config" => {
                emit_config = true;

                let mut need_dialogue = true;

                if let Some(next) = argsi.peek() {
                    if !next.starts_with('-') {
                        let value = argsi.next().unwrap();
                        emit_config_path = value;
                        need_dialogue = false;
                    }
                } else if emit_config_path.len() > 0 {
                    need_dialogue = false;
                }

                if need_dialogue {
                    let files = FileDialog::new()
                        .add_filter("toml", &["toml"])
                        .set_title("Choose Config File")
                        .save_file();
                    emit_config_path = files.unwrap().as_path().to_str().unwrap().to_string();
                }
            }

            "--help" | "-h" => {
                println!("{}", HELP_MSG);
                std::process::exit(0);
            }

            _ => {
                eprintln!("Unknown argument: {} \n{}", arg, HELP_MSG);
            }
        }
    }

    args.setup_aux_outputs();

    if emit_config {
        fs::write(emit_config_path, toml::to_string(&args).unwrap()).unwrap();
    }

    return args;
}
