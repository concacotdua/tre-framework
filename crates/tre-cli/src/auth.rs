use std::io::{self, BufRead, Read};
use std::time::Duration;

use tre_router::postgres::{Client, Config};
use zeroize::Zeroizing;

const USAGE: &str = "Usage: tre auth create <email> [--password-stdin]\n  Set TRE_DATABASE_URL to the migrated Tre database.";

pub fn run(args: &[String]) -> io::Result<()> {
    let help = |arg: &String| matches!(arg.as_str(), "-h" | "--help");
    if match args {
        [] => true,
        [flag] => help(flag),
        [cmd, flag] => cmd == "create" && help(flag),
        _ => false,
    } {
        println!("{USAGE}");
        return Ok(());
    }
    let (email, stdin) = match args {
        [cmd, email] if cmd == "create" => (email, false),
        [cmd, email, flag] if cmd == "create" && flag == "--password-stdin" => (email, true),
        _ => return Err(invalid(USAGE)),
    };
    let email = email.trim().to_ascii_lowercase();
    let address = email.split_once('@').is_some_and(|(local, domain)| {
        !local.is_empty() && !domain.is_empty() && !domain.contains('@')
    });
    if !address || email.len() > 254 || email.bytes().any(|byte| byte <= b' ' || byte >= 127) {
        return Err(invalid("enter a valid ASCII email address"));
    }
    let database_url = Zeroizing::new(
        std::env::var("TRE_DATABASE_URL")
            .map_err(|_| invalid("set TRE_DATABASE_URL to the migrated Tre database"))?,
    );
    let config =
        Config::from_url(&database_url).map_err(|_| invalid("invalid TRE_DATABASE_URL"))?;

    let password = if stdin {
        let mut bytes = Zeroizing::new(Vec::new());
        io::stdin().lock().take(75).read_until(b'\n', &mut bytes)?;
        if bytes.last() == Some(&b'\n') {
            bytes.pop();
            if bytes.last() == Some(&b'\r') {
                bytes.pop();
            }
        }
        let password =
            std::str::from_utf8(&bytes).map_err(|_| invalid("password must be UTF-8"))?;
        Zeroizing::new(password.to_owned())
    } else {
        let password = Zeroizing::new(rpassword::prompt_password("Password: ")?);
        let confirm = Zeroizing::new(rpassword::prompt_password("Confirm password: ")?);
        if *password != *confirm {
            return Err(invalid("passwords do not match"));
        }
        password
    };
    if !(8..=72).contains(&password.len()) || password.contains(['\0', '\r', '\n']) {
        return Err(invalid("password must be 8–72 UTF-8 bytes on one line"));
    }

    let inserted = giong::block_on(async {
        giong::time::timeout(Duration::from_secs(5), async {
            let client = Client::connect(&config).await
                .map_err(|_| io::Error::other("could not connect to the Tre database"))?;
            client.execute(
                "INSERT INTO tre_auth_users (email, password_hash) \
                 VALUES ($1::text, crypt($2::text, gen_salt('bf', 12))) \
                 ON CONFLICT (email) DO NOTHING",
                &[&email, &password.as_str()],
            ).await.map_err(|_| io::Error::other(
                "could not create the account. Check database permissions and apply the session migration",
            ))
        }).await.map_err(|_| io::Error::other(
            "account creation timed out. Check whether the account was created before retrying",
        ))?
    })?;
    if inserted == 0 {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "account already exists",
        ));
    }
    println!("Created account {email}");
    Ok(())
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}
