use clap::{Parser, Subcommand};
use std::future::IntoFuture;
use std::io::{BufRead, IsTerminal, Write};
use std::net::SocketAddr;
use std::process::ExitCode;
use suar::auth::{self, Error};
use suar::config::Config;
use suar::db;
use suar::web::AppState;
use tokio::signal::unix::{SignalKind, signal};

#[derive(Parser)]
#[command(name = "suar", version = suar::VERSION, about = "Server Uptime, Alerts and Resources: one binary, every server in sight.")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Create the database and the administrator account
    Install {
        /// Administrator email (asked for when omitted)
        #[arg(long)]
        email: Option<String>,
    },
    /// Reset the administrator password and sign out every session
    Passwd,
    /// Apply database changes after an upgrade
    Migrate,
    /// Run the dashboard, API and worker
    Serve {
        /// Address to listen on (or SUAR_LISTEN, default 127.0.0.1:8000)
        #[arg(long)]
        listen: Option<String>,
    },
    /// Report this machine's metrics to a dashboard
    Agent {
        /// Dashboard address (or SUAR_URL)
        #[arg(long)]
        url: Option<String>,
        /// Server token (or SUAR_AGENT_TOKEN)
        #[arg(long)]
        token: Option<String>,
        /// Seconds between reports (or SUAR_INTERVAL)
        #[arg(long)]
        interval: Option<String>,
        /// Report once and exit
        #[arg(long)]
        once: bool,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(e) => {
            eprintln!("cannot start: {e}");
            return ExitCode::FAILURE;
        }
    };
    let (name, result) = runtime.block_on(async {
        match cli.command {
            Command::Serve { listen } => ("serve", serve(listen).await.map_err(Some)),
            Command::Agent {
                url,
                token,
                interval,
                once,
            } => {
                let options = suar::agent::Options {
                    url,
                    token,
                    interval,
                    once,
                };
                (
                    "agent",
                    match suar::agent::run(options).await {
                        0 => Ok(()),
                        _ => Err(None),
                    },
                )
            }
            Command::Install { email } => ("install", install(email).await.map_err(Some)),
            Command::Passwd => ("passwd", passwd().await.map_err(Some)),
            Command::Migrate => ("migrate", migrate().await.map_err(Some)),
        }
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            // The agent has already said why.
            if let Some(e) = e {
                eprintln!("{name} failed: {e}");
            }
            ExitCode::FAILURE
        }
    }
}

fn read_line(prompt: &str) -> Result<String, Error> {
    if std::io::stdin().is_terminal() {
        eprint!("{prompt}");
        std::io::stderr().flush()?;
    }
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line)?;
    Ok(line.trim_end_matches(['\r', '\n']).to_owned())
}

/// Never echoed on a terminal; one line of stdin when piped.
fn read_password(prompt: &str) -> Result<String, Error> {
    if std::io::stdin().is_terminal() {
        Ok(rpassword::prompt_password(prompt)?)
    } else {
        read_line(prompt)
    }
}

async fn install(email: Option<String>) -> Result<(), Error> {
    let config = Config::from_env();
    let database = db::path(&config.data_dir);
    if database.exists() && auth::admin_exists(&db::open(&config.data_dir).await?).await? {
        return Err(format!("already installed ({} exists)", database.display()).into());
    }
    let email = match email {
        Some(email) => email,
        None => read_line("Admin email: ")?,
    };
    if !auth::valid_email(&email) {
        return Err("a valid email is required".into());
    }
    let password = new_password("Password")?;
    let db = db::open(&config.data_dir).await?;
    auth::create_admin(&db, &email, &password).await?;
    db.close().await;
    println!("Suar is installed. Start it with `suar serve` and sign in as {email}.");
    Ok(())
}

/// Asks twice on a terminal; reads one line when piped.
fn new_password(label: &str) -> Result<String, Error> {
    let password = read_password(&format!("{label} (min {} characters): ", auth::MIN_PASSWORD))?;
    if std::io::stdin().is_terminal() && read_password("Repeat password: ")? != password {
        return Err("passwords do not match".into());
    }
    if password.len() < auth::MIN_PASSWORD {
        return Err(format!("the password must be at least {} characters", auth::MIN_PASSWORD).into());
    }
    Ok(password)
}

async fn passwd() -> Result<(), Error> {
    let config = Config::from_env();
    if !db::path(&config.data_dir).exists() {
        return Err("not installed. Run: suar install".into());
    }
    let db = db::open(&config.data_dir).await?;
    if !auth::admin_exists(&db).await? {
        return Err("not installed. Run: suar install".into());
    }
    auth::set_password(&db, &new_password("New password")?).await?;
    db.close().await;
    println!("Password changed. Every session has been signed out, and two-factor sign-in is off.");
    Ok(())
}

async fn migrate() -> Result<(), Error> {
    let config = Config::from_env();
    if !db::path(&config.data_dir).exists() {
        return Err("not installed. Run: suar install".into());
    }
    db::open(&config.data_dir).await?.close().await;
    println!("Schema is up to date.");
    Ok(())
}

async fn serve(listen: Option<String>) -> Result<(), Error> {
    let mut config = Config::from_env();
    if let Some(listen) = listen {
        config.listen = listen;
    }
    let listener = tokio::net::TcpListener::bind(&config.listen)
        .await
        .map_err(|e| format!("cannot listen on {}: {e}", config.listen))?;
    let database = db::open(&config.data_dir).await?;
    let state = AppState::new(database, config).await?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut terminate = signal(SignalKind::terminate())?;

    println!("Suar {} listening on http://{}", suar::VERSION, listener.local_addr()?);
    if !auth::admin_exists(&state.db).await? {
        println!("No administrator yet. Run: suar install");
    }
    let worker = tokio::spawn(suar::worker::run(state.clone()));
    let service = suar::web::app(state.clone()).into_make_service_with_connect_info::<SocketAddr>();
    let server = axum::serve(listener, service).into_future();
    // Requests are short; on a signal there is nothing worth waiting for.
    tokio::select! {
        result = server => result?,
        _ = interrupt.recv() => {}
        _ = terminate.recv() => {}
    }
    worker.abort();
    state.db.close().await;
    Ok(())
}
