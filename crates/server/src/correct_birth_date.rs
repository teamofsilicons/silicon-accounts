//! `correct-birth-date`: support corrects a Carbon's date of birth.
//!
//! Whoever is under 21 by the date they gave can't make themselves older alone
//! (`accounts_core::birth_date`), so a typing mistake needs a person who looks at it. That is
//! possible once per account. Apps that may see the date hear of it like of any change, and the
//! Carbon sees it in their history.
//!
//! Usage: `<c:id or uuid> <YYYY-MM-DD> [--apply]`. Without `--apply` it only says what it would do. The
//! database is ACCOUNTS_DATABASE_URL.
//!
//! Exit codes: 0 done (or possible), 1 refused or failed, 2 bad arguments.

use std::process::ExitCode;

use accounts_core::models::{Account, AccountField, ActorKind};
use accounts_core::repo::accounts;
use accounts_core::repo::audit::{self, AuditEntry};
use accounts_core::{ApiError, ApiResult, birth_date, events, normalize, timefmt};
use serde_json::json;
use sqlx::{Connection, PgConnection};
use time::Date;

const USAGE: &str = concat!(
    "correct-birth-date: correct a Carbon's date of birth, once per account\n\n",
    "Usage: correct-birth-date <c:id or uuid> <YYYY-MM-DD> [--apply]\n\n",
    "  --apply   make the change (without it, this only says what it would do)\n\n",
    "The database comes from ACCOUNTS_DATABASE_URL.\n\n",
    "Exit codes: 0 done (or possible), 1 refused or failed, 2 bad arguments."
);

#[derive(Debug, PartialEq, Eq)]
struct Args {
    account: String,
    dob: Date,
    apply: bool,
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Option<Args>, String> {
    let (mut given, mut apply) = (Vec::new(), false);
    for arg in args {
        match arg.as_str() {
            "-h" | "--help" => return Ok(None),
            "--apply" => apply = true,
            other if other.starts_with('-') => return Err(format!("unknown argument '{other}'")),
            _ => given.push(arg),
        }
    }
    let [account, dob] = <[String; 2]>::try_from(given)
        .map_err(|_| "give the account and the right date of birth".to_string())?;
    let dob = timefmt::parse_date(&dob)
        .and_then(|d| normalize::validate_dob(d, timefmt::today_utc()))
        .map_err(|e| format!("the date of birth {e}"))?;
    Ok(Some(Args {
        account,
        dob,
        apply,
    }))
}

/// Corrects the date, tells the account's apps and writes the log, all or nothing. Returns the
/// account before and after.
pub async fn correct(
    conn: &mut PgConnection,
    account: &str,
    dob: Date,
) -> ApiResult<(Account, Account)> {
    let mut tx = conn.begin().await?;
    let found = accounts::by_uuid_or_id(&mut tx, account)
        .await?
        .ok_or_else(|| {
            ApiError::not_found("account_not_found", format!("No account is '{account}'."))
        })?;
    let (before, after) = accounts::correct_dob(&mut tx, &found.uuid, dob).await?;
    events::notify_profile_updated(&mut tx, &after, &[AccountField::Dob]).await?;
    audit::record(
        &mut tx,
        &AuditEntry {
            account_uuid: Some(&after.uuid),
            details: json!({"changed": ["dob"]}),
            ..AuditEntry::new(ActorKind::Internal, None, "account.dob.corrected")
        },
    )
    .await?;
    tx.commit().await?;
    Ok((before, after))
}

/// Runs the command with its arguments (without the program's name) and returns the exit code.
pub fn main(args: impl IntoIterator<Item = String>) -> ExitCode {
    let args = match parse_args(args) {
        Ok(Some(a)) => a,
        Ok(None) => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(e) => {
            eprintln!("error: {e}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime.block_on(run(args)),
        Err(e) => {
            eprintln!("error: could not start: {e}");
            ExitCode::from(1)
        }
    }
}

async fn run(args: Args) -> ExitCode {
    let Some(url) = std::env::var("ACCOUNTS_DATABASE_URL")
        .ok()
        .filter(|v| !v.trim().is_empty())
    else {
        eprintln!("error: ACCOUNTS_DATABASE_URL isn't set");
        return ExitCode::from(2);
    };
    let outcome = async {
        let pool = accounts_core::db::connect_url(&url, 1).await?;
        let mut tx = pool.begin().await?;
        let (before, after) = correct(&mut tx, &args.account, args.dob).await?;
        if args.apply {
            tx.commit().await?;
        } else {
            tx.rollback().await?;
        }
        Ok::<_, ApiError>((before, after))
    }
    .await;
    match outcome {
        Ok((before, after)) => {
            println!(
                "{} ({}): {}{} -> {}",
                after.display_id(),
                after.uuid,
                birth_date::in_words(before.dob),
                if before.dob_given() {
                    ""
                } else {
                    " (nobody gave it)"
                },
                birth_date::in_words(after.dob)
            );
            println!(
                "{}",
                if args.apply {
                    "Corrected. It can't be corrected again."
                } else {
                    "Nothing changed yet: add --apply to correct it. That is possible once."
                }
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {}", e.message);
            ExitCode::from(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::date;

    fn parse(args: &[&str]) -> Result<Option<Args>, String> {
        parse_args(args.iter().map(ToString::to_string))
    }

    #[test]
    fn arguments() {
        let args = parse(&["c:saket", "1990-03-04", "--apply"])
            .unwrap()
            .unwrap();
        assert_eq!(args.account, "c:saket");
        assert_eq!(args.dob, date!(1990 - 03 - 04));
        assert!(args.apply);
        assert!(!parse(&["c:saket", "1990-03-04"]).unwrap().unwrap().apply);
        assert_eq!(parse(&["--help"]), Ok(None));
        for wrong in [
            &["c:saket"][..],
            &["c:saket", "4 March 1990"],
            &["c:saket", "2999-01-01"],
            &["c:saket", "1990-03-04", "--force"],
            &["c:saket", "1990-03-04", "1990-03-05"],
        ] {
            assert!(parse(wrong).is_err(), "{wrong:?}");
        }
    }
}
