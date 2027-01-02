//! Birth dates: which ones somebody really gave, how old that makes a Carbon, and who may change one.
//!
//! **Given or made up.** Every account has a date, so nothing that reads `dob` ever finds none. Where
//! nobody gave one, it is 18 years before the day the account was made ([`made_up`]). Apps get `dob_given`
//! beside `dob`: an age counts only with `dob_given: true`. New accounts say which it is
//! (`dob_given_at`, `dob_made_up`). For accounts from before that, the date itself does: the one 18
//! years before the account was made, a day either way for time zones, was made up; any other was given
//! by somebody. A Silicon's date is the day its account was made. That is known, so it counts as given, and
//! no Silicon is ever asked for a date, turned away or held to one.
//!
//! **Changing it.** Giving a date for the first time is free. After that, whoever is [`OLDEST_LIMIT`] or
//! older by the date we have can correct it freely: no app and no setting asks for a higher age, so it
//! opens nothing. Whoever is younger by it can still say they are younger, but not older: otherwise being
//! turned away would only mean typing another year. Support can correct such a date, once per account
//! ([`crate::repo::accounts::correct_dob`]).

use time::{Date, Month, OffsetDateTime, UtcOffset};

use crate::models::{Account, AccountKind};
use crate::timefmt::format_date;
use crate::{ApiError, Settings};

/// The lowest age an app, an Interface or the service can ask for.
pub const YOUNGEST_LIMIT: u8 = 1;

/// The highest age an app, an Interface or the service can ask for.
pub const OLDEST_LIMIT: u8 = 21;

/// The date of an account nobody gave one for: 18 years before `today` (Feb 29 → Feb 28).
pub fn made_up(today: Date) -> Date {
    let year = today.year() - 18;
    Date::from_calendar_date(year, today.month(), today.day())
        .or_else(|_| Date::from_calendar_date(year, today.month(), 28))
        .unwrap_or(today)
}

/// Whether somebody gave this account's date (see the module docs).
pub fn given(
    kind: AccountKind,
    dob: Date,
    given_at: Option<OffsetDateTime>,
    made_up_dob: Option<Date>,
    created_at: OffsetDateTime,
) -> bool {
    if kind == AccountKind::Silicon || given_at.is_some() {
        return true;
    }
    if made_up_dob == Some(dob) {
        return false;
    }
    let created = created_at.to_offset(UtcOffset::UTC).date();
    let off_by = (dob - made_up(created)).whole_days().abs();
    // Work accounts made without a date got the day they were made.
    off_by > 1 && (created - dob).whole_days() > 1
}

/// Whether somebody born on `dob` is at least `years` old on `today`. Born on Feb 29, they turn a year
/// older on Mar 1 in the years without one.
pub fn is_at_least(dob: Date, years: u8, today: Date) -> bool {
    age(dob, today) >= i32::from(years)
}

/// The age in whole years on `today`.
pub fn age(dob: Date, today: Date) -> i32 {
    let birthday_to_come =
        (u8::from(today.month()), today.day()) < (u8::from(dob.month()), dob.day());
    today.year() - dob.year() - i32::from(birthday_to_come)
}

/// A date as people read it: `4 March 1990`.
pub fn in_words(d: Date) -> String {
    let month = match d.month() {
        Month::January => "January",
        Month::February => "February",
        Month::March => "March",
        Month::April => "April",
        Month::May => "May",
        Month::June => "June",
        Month::July => "July",
        Month::August => "August",
        Month::September => "September",
        Month::October => "October",
        Month::November => "November",
        Month::December => "December",
    };
    format!("{} {month} {}", d.day(), d.year())
}

/// Whether the account's owner may change their date to `new` by themselves (see the module docs).
///
/// Error: 403 `dob_locked`.
pub fn check_own_change(account: &Account, new: Date) -> Result<(), ApiError> {
    if !account.is_active() || new >= account.dob || !account.is_younger_than(OLDEST_LIMIT) {
        return Ok(());
    }
    Err(ApiError::forbidden(
        "dob_locked",
        format!(
            "You gave your date of birth as {}, and you can't change it to an earlier one yourself.",
            in_words(account.dob)
        ),
    )
    .hint("If it is wrong, Silicon Accounts support can correct it once.")
    .detail("dob", format_date(account.dob)))
}

/// Adds where to write about a wrong date (`details.support_email`) to a refusal for one, when
/// there is such an address (`ACCOUNTS_SUPPORT_EMAIL`).
pub fn with_support(e: ApiError, settings: &Settings) -> ApiError {
    match &settings.support_email {
        Some(address) if e.code == "too_young" || e.code == "dob_locked" => {
            e.detail("support_email", address.as_str())
        }
        _ => e,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::{date, datetime};

    const CARBON: AccountKind = AccountKind::Carbon;

    #[test]
    fn the_made_up_date_is_18_years_back() {
        assert_eq!(made_up(date!(2026 - 10 - 06)), date!(2008 - 10 - 06));
        assert_eq!(made_up(date!(2028 - 02 - 29)), date!(2010 - 02 - 28));
    }

    #[test]
    fn a_date_from_before_is_told_apart_by_the_date_itself() {
        let created = datetime!(2026-10-06 23:30 UTC);
        let given = |dob| given(CARBON, dob, None, None, created);
        // Made up in Kolkata, in UTC and in Honolulu.
        assert!(!given(date!(2008 - 10 - 07)));
        assert!(!given(date!(2008 - 10 - 06)));
        assert!(!given(date!(2008 - 10 - 05)));
        assert!(given(date!(2008 - 10 - 04)));
        assert!(given(date!(2008 - 10 - 08)));
        assert!(given(date!(1990 - 03 - 04)));
        // A work account made without a date has the day it was made.
        assert!(!given(date!(2026 - 10 - 06)));
        // Around a leap day.
        let leap = datetime!(2028-02-29 12:00 UTC);
        for made_up in [
            date!(2010 - 02 - 27),
            date!(2010 - 02 - 28),
            date!(2010 - 03 - 01),
        ] {
            assert!(!super::given(CARBON, made_up, None, None, leap));
        }
    }

    #[test]
    fn what_an_account_says_comes_before_the_guess() {
        let created = datetime!(2026-10-06 12:00 UTC);
        let same = date!(2008 - 10 - 06);
        // They really are born on the made-up date, and said so.
        assert!(given(CARBON, same, Some(created), Some(same), created));
        // A date taken over from another account that never had one.
        let taken_over = date!(2005 - 01 - 02);
        assert!(!given(CARBON, taken_over, None, Some(taken_over), created));
        // Changed since, by a server that doesn't keep when.
        assert!(given(
            CARBON,
            date!(1990 - 03 - 04),
            None,
            Some(same),
            created
        ));
    }

    #[test]
    fn a_silicons_date_is_known() {
        let created = datetime!(2026-10-06 12:00 UTC);
        assert!(given(
            AccountKind::Silicon,
            created.date(),
            None,
            None,
            created
        ));
    }

    #[test]
    fn ages_change_on_the_birthday() {
        let dob = date!(2008 - 10 - 06);
        assert_eq!(age(dob, date!(2026 - 10 - 05)), 17);
        assert_eq!(age(dob, date!(2026 - 10 - 06)), 18);
        let leap = date!(2008 - 02 - 29);
        assert!(!is_at_least(leap, 18, date!(2026 - 02 - 28)));
        assert!(is_at_least(leap, 18, date!(2026 - 03 - 01)));
        assert!(is_at_least(leap, 20, date!(2028 - 02 - 29)));
    }

    #[test]
    fn words() {
        assert_eq!(in_words(date!(1990 - 03 - 04)), "4 March 1990");
    }
}
