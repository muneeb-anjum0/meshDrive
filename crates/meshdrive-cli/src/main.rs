//! MeshDrive command line.
mod args;
mod config;
mod output;
use args::*;
use clap::{CommandFactory, Parser};
use config::Store;
use meshdrive_client::{Client, Error, Result};
use meshdrive_protocol::{CURRENT_PROTOCOL_VERSION, EnrollNodeRequest, VerificationStatus};
use output::{diagnostic, progress};
use serde_json::{Value, json};
use std::{
    io::{IsTerminal, Write},
    process::ExitCode,
};

fn confirm(args: &Args, yes: bool, target: impl std::fmt::Display) -> Result<()> {
    if yes {
        return Ok(());
    }
    if args.json
        || args.quiet
        || !std::io::stdin().is_terminal()
        || !std::io::stderr().is_terminal()
    {
        return Err(Error::Invalid);
    }
    writeln!(std::io::stderr(), "Confirm {target} by typing yes")?;
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer)?;
    if answer.trim() == "yes" {
        Ok(())
    } else {
        Err(Error::Cancelled)
    }
}

fn includes_secret(value: &Value, secret: &str) -> bool {
    match value {
        Value::String(s) => s.contains(secret),
        Value::Object(o) => o.values().any(|v| includes_secret(v, secret)),
        Value::Array(a) => a.iter().any(|v| includes_secret(v, secret)),
        _ => false,
    }
}

async fn run(a: &Args) -> Result<(Value, u8)> {
    use Command::*;
    let store = Store::open(a)?;
    match &a.command {
        Init => return Ok((store.show(None)?, 0)),
        Config(s) => return Ok((store.show(Some(s))?, 0)),
        Logout => return Ok((store.logout()?, 0)),
        Rm { id, yes } => confirm(a, *yes, format!("logical deletion of {id}"))?,
        Nodes(crate::Nodes::Retire { id, yes }) => confirm(a, *yes, format!("retirement of {id}"))?,
        _ => {}
    }
    let ca = store.profile.ca()?;
    let token = match &a.command {
        Login {
            token_file,
            token_stdin,
        } => config::input(*token_stdin, token_file.as_deref())?,
        _ => store.load(&ca)?,
    };
    if a.verbose && !a.json {
        writeln!(
            std::io::stderr(),
            "Checking coordinator identity and readiness"
        )?
    }
    let c = Client::connect(store.profile.transport(&ca), token.clone()).await?;
    let mut exit = 0;
    let v = match &a.command {
        Login { .. } => {
            c.cluster().await?;
            store.save(&ca, &token)?;
            json!({"profile":store.name,"authenticated":true})
        }
        Doctor | Status => {
            json!({"profile":store.name,"protocol_version":CURRENT_PROTOCOL_VERSION.as_u16(),"tls":"1.3","authenticated":true,"readiness":c.readiness,"cluster":c.cluster().await?})
        }
        Upload {
            path,
            name,
            replicas,
        } => {
            let name = name
                .as_deref()
                .or_else(|| path.file_name()?.to_str())
                .ok_or(Error::Invalid)?;
            json!(c.upload(path, name, *replicas, progress(a)).await?)
        }
        Download {
            id,
            output,
            overwrite,
        } => {
            let file = c
                .download(*id, output.as_deref(), *overwrite, progress(a))
                .await?;
            json!({"file":file,"verified":true,"output":output.as_ref().map_or_else(||file.name.clone(),|p|p.to_string_lossy().into_owned())})
        }
        Ls(p) => json!(c.files(p.limit, p.offset, None).await?),
        Search { query, page: p } => json!(c.files(p.limit, p.offset, Some(query)).await?),
        Inspect { id, manifest } => {
            let r = c.inspect(*id).await?;
            if *manifest {
                json!(r)
            } else {
                json!({"file":r.file})
            }
        }
        Rename { id, name } => json!(c.rename(*id, name).await?),
        Rm { id, .. } => {
            json!({"file":c.delete(*id).await?,"logical_deletion":true,"physical_gc":false})
        }
        Verify { id } => {
            let r = c.verify(*id).await?;
            exit = match r.status {
                VerificationStatus::Valid if r.replicas.below_requirement > 0 => 8,
                VerificationStatus::Valid => 0,
                VerificationStatus::Unavailable => 8,
                _ => 5,
            };
            json!(r)
        }
        Nodes(cmd) => match cmd {
            crate::Nodes::List(p) => json!(c.nodes(p.limit, p.offset).await?),
            crate::Nodes::Inspect { id } => json!(c.node(*id).await?),
            crate::Nodes::Register {
                id,
                name,
                url,
                credential_ref,
                failure_domain,
            } => json!(
                c.register(&EnrollNodeRequest {
                    expected_node_id: *id,
                    display_name: name.clone(),
                    endpoint_url: url.clone(),
                    outbound_credential_ref: credential_ref.clone(),
                    failure_domain: failure_domain.clone()
                })
                .await?
            ),
            crate::Nodes::Drain { id } => json!(c.start_drain(*id).await?),
            crate::Nodes::DrainStatus { id } => json!(c.drain_status(*id).await?),
            crate::Nodes::CancelDrain { id } => json!(c.cancel_drain(*id).await?),
            crate::Nodes::Retire { id, .. } => json!(c.retire(*id).await?),
        },
        Transfers(crate::Transfers::List(p)) => json!(c.transfers(p.limit, p.offset).await?),
        Transfers(crate::Transfers::Inspect { id }) => json!(c.transfer(*id).await?),
        Repairs(cmd) => match cmd {
            crate::Repairs::List { page: p, state } => {
                json!(c.repairs(p.after, p.limit, state.as_deref()).await?)
            }
            crate::Repairs::Inspect { id } => json!(c.repair(*id).await?),
            crate::Repairs::Evaluate { id } => json!(c.evaluate(*id).await?),
            crate::Repairs::Protection { id } => json!(c.protection(*id).await?),
            crate::Repairs::Orphans(p) => json!(c.orphans(p.after, p.limit).await?),
        },
        _ => return Err(Error::Invalid),
    };
    if includes_secret(&v, token.expose_secret()) {
        return Err(Error::Malformed);
    }
    Ok((v, exit))
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let a = match Args::try_parse() {
        Ok(args) => args,
        Err(e) if !e.use_stderr() => {
            return if e.print().is_ok() {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            };
        }
        Err(_) => {
            let machine = std::env::args_os().any(|s| s == "--json");
            return diagnostic(&Error::Invalid, machine).into();
        }
    };
    if let Command::Completion { shell } = a.command {
        let mut data = Vec::new();
        clap_complete::generate(shell, &mut Args::command(), "meshdrive", &mut data);
        return if std::io::stdout().write_all(&data).is_ok() {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    let result = tokio::select! {biased;
    _=tokio::signal::ctrl_c()=>Err(Error::Cancelled),
    r=run(&a)=>r,
    };
    match result {
        Ok((v, code)) => match output::display(&a, &v) {
            Ok(()) => code.into(),
            Err(_) => diagnostic(&Error::Local, a.json).into(),
        },
        Err(e) => diagnostic(&e, a.json).into(),
    }
}
