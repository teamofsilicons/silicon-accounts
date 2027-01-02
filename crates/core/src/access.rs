//! Whether a Carbon may be signed into an app without the hosted sign-in pages (a device
//! sign-in approved on the account site): the app's domain rule and its required details, the
//! same rules the pages and short-lived tokens apply.

use crate::error::{ApiError, ApiResult};
use crate::models::{Account, ContactField, SigninConfig};
use crate::repo::contacts;
use sqlx::PgConnection;

/// Whether the account has a detail an app asks for: a verified primary email or phone, a date of
/// birth somebody gave (see [`crate::birth_date`]); every account has a timezone.
pub async fn has_detail(
    conn: &mut PgConnection,
    account: &Account,
    field: ContactField,
) -> ApiResult<bool> {
    Ok(match field {
        ContactField::Email => contacts::primary_email(conn, &account.uuid)
            .await?
            .is_some_and(|c| c.verified),
        ContactField::Phone => contacts::primary_phone(conn, &account.uuid)
            .await?
            .is_some_and(|c| c.verified),
        ContactField::Dob => account.dob_given(),
        ContactField::Timezone => true,
    })
}

/// The command that adds a missing detail (`silicon-accounts email add …`).
pub fn command_to_add(field: ContactField) -> String {
    match field {
        ContactField::Dob => "silicon-accounts profile set --dob <YYYY-MM-DD>".into(),
        ContactField::Timezone => "silicon-accounts profile set --timezone <zone>".into(),
        other => format!("silicon-accounts {} add …", other.as_str()),
    }
}

/// 403 `too_young`: by the date of birth they gave, the Carbon is younger than `name` lets in.
pub fn too_young(name: &str, min_age: u8, account: &Account) -> ApiError {
    ApiError::forbidden(
        "too_young",
        format!("{name} is for people who are {min_age} or older."),
    )
    .hint(format!(
        "If the date of birth on {} is wrong, Silicon Accounts support can correct it once.",
        account.display_id()
    ))
    .detail("min_age", min_age)
}

/// [`too_young`] when the app or Interface called `name` has a `min_age` and this account doesn't
/// reach it. A Silicon always passes, and so does a Carbon who never gave a date: a date that is
/// missing is asked for, not judged.
pub fn check_age(name: &str, min_age: Option<u8>, account: &Account) -> ApiResult<()> {
    match min_age {
        Some(years) if account.is_younger_than(years) => Err(too_young(name, years, account)),
        _ => Ok(()),
    }
}

/// `Ok(())` when `carbon` may sign into the app as it is now; else 403
/// `email_domain_not_allowed` (no verified email at the app's `allowed_email_domains`), 409
/// `requirements_missing` (`details.missing`: a required email, phone or date of birth it doesn't
/// have yet) or 403 `too_young` (the app's `min_age`).
pub async fn carbon_may_sign_in(
    conn: &mut PgConnection,
    config: &SigninConfig,
    carbon: &Account,
    app_name: &str,
) -> ApiResult<()> {
    if !config.allowed_email_domains.is_empty() {
        let verified = contacts::verified_emails(conn, &carbon.uuid).await?;
        if !verified.iter().any(|e| config.email_domain_allowed(e)) {
            return Err(ApiError::forbidden(
                "email_domain_not_allowed",
                format!(
                    "{app_name} only lets in Carbons with a verified email at {}, and {} has none.",
                    config.allowed_email_domains.join(", "),
                    carbon.display_id()
                ),
            )
            .hint("Add and verify an email at one of those domains on the account site, then try again.")
            .detail("allowed_domains", config.allowed_email_domains.clone()));
        }
    }
    let mut missing: Vec<&'static str> = Vec::new();
    for f in &config.required_fields {
        if !has_detail(conn, carbon, *f).await? {
            missing.push(f.as_str());
        }
    }
    if !missing.is_empty() {
        let labels: Vec<String> = missing
            .iter()
            .filter_map(|m| ContactField::parse(m))
            .map(|f| f.label().to_lowercase())
            .collect();
        return Err(ApiError::conflict(
            "requirements_missing",
            format!(
                "{app_name} requires your {}, which your account doesn't have yet.",
                labels.join(" and ")
            ),
        )
        .hint(format!(
            "Add it on the account site (or with {}), then try again.",
            missing
                .iter()
                .filter_map(|m| ContactField::parse(m))
                .map(|f| format!("`{}`", command_to_add(f)))
                .collect::<Vec<_>>()
                .join(", ")
        ))
        .detail("missing", missing));
    }
    check_age(app_name, config.min_age, carbon)
}
