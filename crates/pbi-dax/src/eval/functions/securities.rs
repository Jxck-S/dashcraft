//! Financial functions with dates: the coupon functions (`COUPDAYBS` …
//! `COUPPCD`), accrued interest (`ACCRINT`, `ACCRINTM`), discounted
//! securities (`DISC`, `INTRATE`, `PRICEDISC`, `RECEIVED`, `YIELDDISC`,
//! `PRICEMAT`, `YIELDMAT`), Treasury bills (`TBILLEQ`, `TBILLPRICE`,
//! `TBILLYIELD`), coupon bonds (`PRICE`, `YIELD`, `DURATION`,
//! `MDURATION`), bonds with an odd first or last period (`ODDFPRICE`,
//! `ODDFYIELD`, `ODDLPRICE`, `ODDLYIELD`), French depreciation
//! (`AMORLINC`, `AMORDEGRC`) and dated cash flows (`XNPV`, `XIRR`).
//!
//! The formulas and argument checks follow Microsoft's DAX function
//! reference. Conventions:
//!
//! - Dates are truncated to whole days; `frequency` (1, 2 or 4) and
//!   `basis` (0 US 30/360, 1 actual/actual, 2 actual/360, 3 actual/365,
//!   4 European 30/360) are rounded.
//! - Coupon dates step back from maturity (or from the first or last
//!   coupon date of an odd period) by `12 / frequency` months; when that
//!   anchor is the last day of a month, every coupon date is.
//! - Day counts use the basis: 30/360 for bases 0 and 4 (as `YEARFRAC`
//!   counts them), actual days otherwise. A coupon period is `360 /
//!   frequency` days long, `365 / frequency` with basis 3 and its actual
//!   length with basis 1.
//! - Yields with no closed form are solved by bisection on the price,
//!   which decreases as the yield grows, to full precision.
//! - A `NaN` or infinite number argument (`0/0`, `1/0`) is an error, like
//!   most such arguments in Power BI Desktop; `XNPV` with a `NaN` rate
//!   returns `NaN`, as Desktop does.

use pbi_engine::Value;

use super::math::{R, finite, invalid, num, num_or, ok, real};
use super::time::{
    add_months, date_value, day_arg, day_number, day_of, days_360, days_in_month, year_frac, ymd,
};
use super::{Builtin, arg, arity, opt_arg, scalar_fn};
use crate::eval::context::Env;
use crate::eval::error::{DaxError, Result};
use crate::eval::interp::Interp;
use crate::eval::ops;
use crate::syntax::Expr;

pub(super) const BUILTINS: &[Builtin] = &[
    scalar_fn("COUPDAYBS", coupdaybs),
    scalar_fn("COUPDAYS", coupdays),
    scalar_fn("COUPDAYSNC", coupdaysnc),
    scalar_fn("COUPNCD", coupncd),
    scalar_fn("COUPNUM", coupnum),
    scalar_fn("COUPPCD", couppcd),
    scalar_fn("ACCRINT", accrint),
    scalar_fn("ACCRINTM", accrintm),
    scalar_fn("DISC", disc),
    scalar_fn("INTRATE", intrate),
    scalar_fn("PRICEDISC", pricedisc),
    scalar_fn("RECEIVED", received),
    scalar_fn("YIELDDISC", yielddisc),
    scalar_fn("PRICEMAT", pricemat),
    scalar_fn("YIELDMAT", yieldmat),
    scalar_fn("TBILLEQ", tbilleq),
    scalar_fn("TBILLPRICE", tbillprice),
    scalar_fn("TBILLYIELD", tbillyield),
    scalar_fn("PRICE", price),
    scalar_fn("YIELD", yield_),
    scalar_fn("DURATION", duration),
    scalar_fn("MDURATION", mduration),
    scalar_fn("ODDFPRICE", oddfprice),
    scalar_fn("ODDFYIELD", oddfyield),
    scalar_fn("ODDLPRICE", oddlprice),
    scalar_fn("ODDLYIELD", oddlyield),
    scalar_fn("AMORLINC", amorlinc),
    scalar_fn("AMORDEGRC", amordegrc),
    scalar_fn("XNPV", xnpv),
    scalar_fn("XIRR", xirr),
];

/// Upper bound on the coupon periods walked through (10 000 years of
/// quarterly coupons is 40 000).
const MAX_PERIODS: i64 = 100_000;

/// Upper bound on the depreciation periods `AMORDEGRC` walks through.
const MAX_DEPRECIATION_PERIODS: i64 = 1_000_000;

/// Steps of the `XIRR` sign walk (doubling, then halving) before it gives up.
const XIRR_ITERATIONS: usize = 400;

// ---- arguments -------------------------------------------------------------

/// `frequency`: rounded, 1, 2 or 4.
fn frequency(i: &Interp<'_>, env: &Env, f: &str, args: &[Expr], n: usize) -> Result<i64> {
    let x = num(i, env, f, args, n)?.round();
    if x == 1.0 || x == 2.0 || x == 4.0 {
        Ok(x as i64)
    } else {
        Err(invalid(f, "frequency must be 1, 2 or 4"))
    }
}

/// Optional `basis`: rounded, 0 to 4 (0 when omitted).
fn basis(i: &Interp<'_>, env: &Env, f: &str, args: &[Expr], n: usize) -> Result<i64> {
    let x = num_or(i, env, args, n, 0.0)?.round();
    if (0.0..=4.0).contains(&x) {
        Ok(x as i64)
    } else {
        Err(invalid(f, "basis must be 0, 1, 2, 3 or 4"))
    }
}

/// A date argument as a day number (BLANK is the zero date).
fn date(i: &Interp<'_>, env: &Env, f: &str, args: &[Expr], n: usize) -> Result<i64> {
    day_arg(i, env, f, args, n)
}

// ---- day counts and coupon schedules ---------------------------------------

/// Days from `a` to `b` under `basis`.
fn days(a: i64, b: i64, basis: i64) -> f64 {
    match basis {
        0 => days_360(a, b, false) as f64,
        4 => days_360(a, b, true) as f64,
        _ => (b - a) as f64,
    }
}

/// Length in days of the coupon period `lo..hi` under `basis`.
fn period_days(lo: i64, hi: i64, freq: i64, basis: i64) -> f64 {
    match basis {
        1 => (hi - lo) as f64,
        3 => 365.0 / freq as f64,
        _ => 360.0 / freq as f64,
    }
}

/// Coupon dates every `12 / frequency` months from an anchor date.
#[derive(Clone, Copy)]
struct Schedule {
    year: i64,
    month: i64,
    day: u32,
    step: i64,
}

impl Schedule {
    fn new(anchor: i64, freq: i64) -> Self {
        let (year, month, day) = ymd(anchor);
        let month_end = day == days_in_month(year, month);
        Self {
            year,
            month: i64::from(month),
            day: if month_end { 31 } else { day },
            step: 12 / freq.max(1),
        }
    }

    /// The coupon date `k` periods after the anchor (before it when
    /// negative).
    fn at(&self, f: &str, k: i64) -> Result<i64> {
        k.checked_mul(self.step)
            .and_then(|m| self.month.checked_add(m))
            .and_then(|m| day_number(self.year, m, self.day))
            .ok_or_else(|| invalid(f, "a coupon date is out of range"))
    }

    /// The index `k` of the first coupon date after `day`:
    /// `at(k − 1) <= day < at(k)`.
    fn after(&self, f: &str, day: i64) -> Result<i64> {
        let (y, m, _) = ymd(day);
        let months = y
            .checked_sub(self.year)
            .and_then(|d| d.checked_mul(12))
            .and_then(|d| d.checked_add(i64::from(m) - self.month))
            .ok_or_else(|| invalid(f, "a date is out of range"))?;
        let mut k = months.div_euclid(self.step);
        for _ in 0..4 {
            if self.at(f, k)? <= day {
                k += 1;
            }
            if self.at(f, k - 1)? > day {
                k -= 1;
            }
        }
        if self.at(f, k - 1)? <= day && day < self.at(f, k)? {
            Ok(k)
        } else {
            Err(invalid(f, "a coupon date is out of range"))
        }
    }
}

/// The coupon period around a settlement date.
struct Coupons {
    /// Previous and next coupon dates.
    pcd: i64,
    ncd: i64,
    /// Coupons payable from settlement to maturity.
    count: i64,
    /// Days from the previous coupon date to settlement (`A`).
    accrued: f64,
    /// Days in the coupon period (`E`).
    length: f64,
    /// Days from settlement to the next coupon date (`DSC`).
    to_next: f64,
}

fn coupons(f: &str, settlement: i64, maturity: i64, freq: i64, basis: i64) -> Result<Coupons> {
    if settlement >= maturity {
        return Err(invalid(f, "settlement must be before maturity"));
    }
    let schedule = Schedule::new(maturity, freq);
    let k = schedule.after(f, settlement)?;
    let (pcd, ncd) = (schedule.at(f, k - 1)?, schedule.at(f, k)?);
    let count = 1 - k;
    if count > MAX_PERIODS {
        return Err(invalid(f, "too many coupon periods"));
    }
    let accrued = days(pcd, settlement, basis);
    let length = period_days(pcd, ncd, freq, basis);
    let to_next = match basis {
        0 => length - accrued,
        4 => days_360(settlement, ncd, true) as f64,
        _ => (ncd - settlement) as f64,
    };
    Ok(Coupons {
        pcd,
        ncd,
        count,
        accrued,
        length,
        to_next,
    })
}

/// `COUP*(settlement, maturity, frequency[, basis])` arguments.
fn coupon_args(i: &Interp<'_>, env: &Env, f: &str, args: &[Expr]) -> Result<Coupons> {
    arity(f, args, 3, 4)?;
    let settlement = date(i, env, f, args, 0)?;
    let maturity = date(i, env, f, args, 1)?;
    let freq = frequency(i, env, f, args, 2)?;
    let basis = basis(i, env, f, args, 3)?;
    coupons(f, settlement, maturity, freq, basis)
}

/// `COUPDAYBS`: days from the beginning of the coupon period to settlement.
fn coupdaybs(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    real("COUPDAYBS", coupon_args(i, env, "COUPDAYBS", args)?.accrued)
}

/// `COUPDAYS`: days in the coupon period that contains settlement.
fn coupdays(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    real("COUPDAYS", coupon_args(i, env, "COUPDAYS", args)?.length)
}

/// `COUPDAYSNC`: days from settlement to the next coupon date.
fn coupdaysnc(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    real(
        "COUPDAYSNC",
        coupon_args(i, env, "COUPDAYSNC", args)?.to_next,
    )
}

/// `COUPNCD`: the next coupon date after settlement.
fn coupncd(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    ok(date_value(coupon_args(i, env, "COUPNCD", args)?.ncd))
}

/// `COUPNUM`: coupons payable between settlement and maturity.
fn coupnum(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    real(
        "COUPNUM",
        coupon_args(i, env, "COUPNUM", args)?.count as f64,
    )
}

/// `COUPPCD`: the coupon date on or before settlement.
fn couppcd(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    ok(date_value(coupon_args(i, env, "COUPPCD", args)?.pcd))
}

// ---- accrued interest ------------------------------------------------------

/// `ACCRINT(issue, first_interest, settlement, rate, par, frequency[,
/// basis][, calc_method = TRUE])`: `par × rate / frequency × Σ Aᵢ/NLᵢ`
/// over the quasi-coupon periods (stepped from `first_interest`) between
/// issue and settlement; a whole period counts 1. With `calc_method`
/// FALSE the accrual starts at the first quasi-coupon date after issue.
fn accrint(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    const F: &str = "ACCRINT";
    arity(F, args, 6, 8)?;
    let issue = date(i, env, F, args, 0)?;
    let first = date(i, env, F, args, 1)?;
    let settlement = date(i, env, F, args, 2)?;
    let rate = finite(i, env, F, args, 3)?;
    let par = finite(i, env, F, args, 4)?;
    let freq = frequency(i, env, F, args, 5)?;
    let basis = basis(i, env, F, args, 6)?;
    let from_issue = match opt_arg(args, 7) {
        Some(e) => ops::is_true(&i.scalar(env, e)?)?,
        None => true,
    };
    if issue >= settlement {
        return Err(invalid(F, "issue must be before settlement"));
    }
    if rate <= 0.0 || par <= 0.0 {
        return Err(invalid(F, "rate and par must be greater than 0"));
    }
    let schedule = Schedule::new(first, freq);
    let first_k = schedule.after(F, issue)?;
    let start = if from_issue {
        issue
    } else {
        issue.max(schedule.at(F, first_k)?)
    };
    let mut total = 0.0;
    for k in first_k..first_k.saturating_add(MAX_PERIODS) {
        let lo = schedule.at(F, k - 1)?;
        if lo >= settlement {
            return real(F, par * rate / freq as f64 * total);
        }
        let hi = schedule.at(F, k)?;
        let (a, b) = (start.max(lo), settlement.min(hi));
        if a == lo && b == hi {
            total += 1.0;
        } else if b > a {
            total += days(a, b, basis) / period_days(lo, hi, freq, basis);
        }
    }
    Err(invalid(F, "too many coupon periods"))
}

/// `ACCRINTM(issue, settlement, rate, par[, basis])`: accrued interest of
/// a security that pays at maturity.
fn accrintm(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    const F: &str = "ACCRINTM";
    arity(F, args, 4, 5)?;
    let issue = date(i, env, F, args, 0)?;
    let settlement = date(i, env, F, args, 1)?;
    let rate = finite(i, env, F, args, 2)?;
    let par = finite(i, env, F, args, 3)?;
    let basis = basis(i, env, F, args, 4)?;
    if issue >= settlement {
        return Err(invalid(F, "issue must be before settlement"));
    }
    if rate <= 0.0 || par <= 0.0 {
        return Err(invalid(F, "rate and par must be greater than 0"));
    }
    real(F, par * rate * year_frac(issue, settlement, basis))
}

// ---- discounted securities -------------------------------------------------

/// `F(settlement, maturity, x, y[, basis])` arguments: `x`, `y` (both
/// must be positive) and the year fraction from settlement to maturity.
fn discounted_args(i: &Interp<'_>, env: &Env, f: &str, args: &[Expr]) -> Result<(f64, f64, f64)> {
    arity(f, args, 4, 5)?;
    let settlement = date(i, env, f, args, 0)?;
    let maturity = date(i, env, f, args, 1)?;
    let x = finite(i, env, f, args, 2)?;
    let y = finite(i, env, f, args, 3)?;
    let basis = basis(i, env, f, args, 4)?;
    if settlement >= maturity {
        return Err(invalid(f, "settlement must be before maturity"));
    }
    if x <= 0.0 || y <= 0.0 {
        return Err(invalid(f, "the amounts and rates must be greater than 0"));
    }
    Ok((x, y, year_frac(settlement, maturity, basis)))
}

/// `DISC(settlement, maturity, pr, redemption[, basis])`: discount rate.
fn disc(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    let (pr, redemption, years) = discounted_args(i, env, "DISC", args)?;
    real("DISC", (redemption - pr) / redemption / years)
}

/// `INTRATE(settlement, maturity, investment, redemption[, basis])`:
/// interest rate of a fully invested security.
fn intrate(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    let (investment, redemption, years) = discounted_args(i, env, "INTRATE", args)?;
    real("INTRATE", (redemption - investment) / investment / years)
}

/// `PRICEDISC(settlement, maturity, discount, redemption[, basis])`:
/// price per $100 face value of a discounted security.
fn pricedisc(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    let (discount, redemption, years) = discounted_args(i, env, "PRICEDISC", args)?;
    real("PRICEDISC", redemption - discount * redemption * years)
}

/// `RECEIVED(settlement, maturity, investment, discount[, basis])`: amount
/// received at maturity of a fully invested security.
fn received(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    let (investment, discount, years) = discounted_args(i, env, "RECEIVED", args)?;
    let denominator = 1.0 - discount * years;
    if denominator == 0.0 {
        return Err(invalid("RECEIVED", "division by zero"));
    }
    real("RECEIVED", investment / denominator)
}

/// `YIELDDISC(settlement, maturity, pr, redemption[, basis])`: annual
/// yield of a discounted security.
fn yielddisc(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    let (pr, redemption, years) = discounted_args(i, env, "YIELDDISC", args)?;
    real("YIELDDISC", (redemption - pr) / pr / years)
}

/// `F(settlement, maturity, issue, rate, x[, basis])` arguments of the
/// securities that pay at maturity: `rate`, `x` and the year fractions
/// issue → maturity, settlement → maturity and issue → settlement.
struct AtMaturity {
    rate: f64,
    x: f64,
    issue_to_maturity: f64,
    settlement_to_maturity: f64,
    issue_to_settlement: f64,
}

fn at_maturity_args(i: &Interp<'_>, env: &Env, f: &str, args: &[Expr]) -> Result<AtMaturity> {
    arity(f, args, 5, 6)?;
    let settlement = date(i, env, f, args, 0)?;
    let maturity = date(i, env, f, args, 1)?;
    let issue = date(i, env, f, args, 2)?;
    let rate = finite(i, env, f, args, 3)?;
    let x = finite(i, env, f, args, 4)?;
    let basis = basis(i, env, f, args, 5)?;
    if settlement >= maturity {
        return Err(invalid(f, "settlement must be before maturity"));
    }
    if rate < 0.0 {
        return Err(invalid(f, "rate cannot be negative"));
    }
    let signed = |a: i64, b: i64| {
        let y = year_frac(a, b, basis);
        if b < a { -y } else { y }
    };
    Ok(AtMaturity {
        rate,
        x,
        issue_to_maturity: signed(issue, maturity),
        settlement_to_maturity: signed(settlement, maturity),
        issue_to_settlement: signed(issue, settlement),
    })
}

/// `PRICEMAT(settlement, maturity, issue, rate, yld[, basis])`: price per
/// $100 face value of a security that pays interest at maturity.
fn pricemat(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    let m = at_maturity_args(i, env, "PRICEMAT", args)?;
    let yld = m.x;
    if yld < 0.0 {
        return Err(invalid("PRICEMAT", "yld cannot be negative"));
    }
    let value = (100.0 + m.issue_to_maturity * m.rate * 100.0)
        / (1.0 + m.settlement_to_maturity * yld)
        - m.issue_to_settlement * m.rate * 100.0;
    real("PRICEMAT", value)
}

/// `YIELDMAT(settlement, maturity, issue, rate, pr[, basis])`: annual
/// yield of a security that pays interest at maturity.
fn yieldmat(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    let m = at_maturity_args(i, env, "YIELDMAT", args)?;
    let pr = m.x;
    if pr <= 0.0 {
        return Err(invalid("YIELDMAT", "pr must be greater than 0"));
    }
    let paid = pr / 100.0 + m.issue_to_settlement * m.rate;
    let value = ((1.0 + m.issue_to_maturity * m.rate) - paid) / paid / m.settlement_to_maturity;
    real("YIELDMAT", value)
}

// ---- Treasury bills --------------------------------------------------------

/// `TBILL*(settlement, maturity, x)` arguments: `x` (must be positive)
/// and the actual days from settlement to maturity, at most one year.
fn tbill_args(i: &Interp<'_>, env: &Env, f: &str, args: &[Expr]) -> Result<(f64, f64)> {
    arity(f, args, 3, 3)?;
    let settlement = date(i, env, f, args, 0)?;
    let maturity = date(i, env, f, args, 1)?;
    let x = finite(i, env, f, args, 2)?;
    let year_later = add_months(settlement, 12).ok_or_else(|| invalid(f, "date out of range"))?;
    if settlement >= maturity || maturity > year_later {
        return Err(invalid(
            f,
            "maturity must be after settlement and at most one year later",
        ));
    }
    if x <= 0.0 {
        return Err(invalid(f, "the discount or price must be greater than 0"));
    }
    Ok((x, (maturity - settlement) as f64))
}

/// `TBILLEQ(settlement, maturity, discount)`: bond-equivalent yield.
fn tbilleq(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    let (discount, dsm) = tbill_args(i, env, "TBILLEQ", args)?;
    let denominator = 360.0 - discount * dsm;
    if denominator <= 0.0 {
        return Err(invalid("TBILLEQ", "the discount is too large"));
    }
    real("TBILLEQ", 365.0 * discount / denominator)
}

/// `TBILLPRICE(settlement, maturity, discount)`: price per $100 face value.
fn tbillprice(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    let (discount, dsm) = tbill_args(i, env, "TBILLPRICE", args)?;
    real("TBILLPRICE", 100.0 * (1.0 - discount * dsm / 360.0))
}

/// `TBILLYIELD(settlement, maturity, pr)`: yield.
fn tbillyield(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    let (pr, dsm) = tbill_args(i, env, "TBILLYIELD", args)?;
    real("TBILLYIELD", (100.0 - pr) / pr * 360.0 / dsm)
}

// ---- coupon bonds ----------------------------------------------------------

/// Price per $100 face value of a bond with regular coupons.
fn bond_price(c: &Coupons, freq: f64, rate: f64, yld: f64, redemption: f64) -> f64 {
    let coupon = 100.0 * rate / freq;
    let accrued = coupon * c.accrued / c.length;
    let t = c.to_next / c.length;
    if c.count == 1 {
        return (redemption + coupon) / (1.0 + t * yld / freq) - accrued;
    }
    let v = 1.0 + yld / freq;
    let mut value = redemption / v.powf(c.count as f64 - 1.0 + t);
    for k in 1..=c.count {
        value += coupon / v.powf(k as f64 - 1.0 + t);
    }
    value - accrued
}

/// Solves `price(yld) = target` for a price that decreases as the yield
/// grows, by bisection; the yield stays above `-freq` (where the discount
/// factor reaches zero).
fn solve_yield(f: &str, freq: f64, target: f64, price: impl Fn(f64) -> f64) -> Result<f64> {
    let gap = |y: f64| price(y) - target;
    let none = || invalid(f, "no yield gives this price");
    let mut lo = 0.0;
    let mut k = 0;
    // NaN counts as "not reached" so the search keeps moving.
    while gap(lo).is_nan() || gap(lo) < 0.0 {
        k += 1;
        if k > 60 {
            return Err(none());
        }
        lo = -freq * (1.0 - 0.5f64.powi(k));
    }
    let mut hi = 1.0;
    k = 0;
    while gap(hi).is_nan() || gap(hi) > 0.0 {
        k += 1;
        if k > 60 {
            return Err(none());
        }
        hi *= 2.0;
    }
    for _ in 0..200 {
        let mid = 0.5 * (lo + hi);
        if mid <= lo || mid >= hi {
            break;
        }
        if gap(mid) > 0.0 {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    Ok(0.5 * (lo + hi))
}

/// `PRICE(settlement, maturity, rate, yld, redemption, frequency[,
/// basis])`: price per $100 face value of a bond with periodic interest.
fn price(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    const F: &str = "PRICE";
    arity(F, args, 6, 7)?;
    let settlement = date(i, env, F, args, 0)?;
    let maturity = date(i, env, F, args, 1)?;
    let rate = finite(i, env, F, args, 2)?;
    let yld = finite(i, env, F, args, 3)?;
    let redemption = finite(i, env, F, args, 4)?;
    let freq = frequency(i, env, F, args, 5)?;
    let basis = basis(i, env, F, args, 6)?;
    if rate < 0.0 || yld < 0.0 {
        return Err(invalid(F, "rate and yld cannot be negative"));
    }
    if redemption <= 0.0 {
        return Err(invalid(F, "redemption must be greater than 0"));
    }
    let c = coupons(F, settlement, maturity, freq, basis)?;
    real(F, bond_price(&c, freq as f64, rate, yld, redemption))
}

/// `YIELD(settlement, maturity, rate, pr, redemption, frequency[, basis])`:
/// yield of a bond with periodic interest (closed form for one coupon
/// period left, else solved on `PRICE`).
fn yield_(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    const F: &str = "YIELD";
    arity(F, args, 6, 7)?;
    let settlement = date(i, env, F, args, 0)?;
    let maturity = date(i, env, F, args, 1)?;
    let rate = finite(i, env, F, args, 2)?;
    let pr = finite(i, env, F, args, 3)?;
    let redemption = finite(i, env, F, args, 4)?;
    let freq = frequency(i, env, F, args, 5)?;
    let basis = basis(i, env, F, args, 6)?;
    if rate < 0.0 {
        return Err(invalid(F, "rate cannot be negative"));
    }
    if pr <= 0.0 || redemption <= 0.0 {
        return Err(invalid(F, "pr and redemption must be greater than 0"));
    }
    let c = coupons(F, settlement, maturity, freq, basis)?;
    let f = freq as f64;
    if c.count <= 1 {
        let paid = pr / 100.0 + c.accrued / c.length * rate / f;
        let value = ((redemption / 100.0 + rate / f) - paid) / paid * f * c.length / c.to_next;
        return real(F, value);
    }
    let y = solve_yield(F, f, pr, |y| bond_price(&c, f, rate, y, redemption))?;
    real(F, y)
}

/// Macaulay duration of a bond with $100 face value (in years).
fn macaulay(c: &Coupons, freq: f64, coupon_rate: f64, yld: f64) -> f64 {
    let coupon = 100.0 * coupon_rate / freq;
    let v = 1.0 + yld / freq;
    let t0 = c.to_next / c.length;
    let (mut weighted, mut total) = (0.0, 0.0);
    for k in 1..=c.count {
        let t = k as f64 - 1.0 + t0;
        let flow = if k == c.count { coupon + 100.0 } else { coupon };
        let pv = flow / v.powf(t);
        weighted += t * pv;
        total += pv;
    }
    weighted / total / freq
}

/// `DURATION`/`MDURATION(settlement, maturity, coupon, yld, frequency[,
/// basis])`: Macaulay duration, or modified (`÷ (1 + yld/frequency)`).
fn durations(i: &Interp<'_>, env: &Env, args: &[Expr], f: &str, modified: bool) -> R {
    arity(f, args, 5, 6)?;
    let settlement = date(i, env, f, args, 0)?;
    let maturity = date(i, env, f, args, 1)?;
    let coupon = finite(i, env, f, args, 2)?;
    let yld = finite(i, env, f, args, 3)?;
    let freq = frequency(i, env, f, args, 4)?;
    let basis = basis(i, env, f, args, 5)?;
    if coupon < 0.0 || yld < 0.0 {
        return Err(invalid(f, "coupon and yld cannot be negative"));
    }
    let c = coupons(f, settlement, maturity, freq, basis)?;
    let fr = freq as f64;
    let d = macaulay(&c, fr, coupon, yld);
    real(f, if modified { d / (1.0 + yld / fr) } else { d })
}

fn duration(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    durations(i, env, args, "DURATION", false)
}

fn mduration(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    durations(i, env, args, "MDURATION", true)
}

// ---- odd first and last periods --------------------------------------------

/// The terms of a bond with an odd (short or long) first period.
struct OddFirst {
    /// Regular coupons after the first coupon.
    regular: i64,
    /// `Σ DCᵢ/NLᵢ` over the quasi-coupon periods from issue to the first
    /// coupon.
    paid: f64,
    /// `Σ Aᵢ/NLᵢ` (accrued at settlement).
    accrued: f64,
    /// Periods from settlement to the first coupon: `N_q + DSC/E`.
    to_first: f64,
}

fn odd_first(
    f: &str,
    (settlement, maturity, issue, first): (i64, i64, i64, i64),
    freq: i64,
    basis: i64,
) -> Result<OddFirst> {
    if !(maturity > first && first > settlement && settlement > issue) {
        return Err(invalid(
            f,
            "the dates must satisfy maturity > first_coupon > settlement > issue",
        ));
    }
    let regular = 1 - Schedule::new(maturity, freq).after(f, first)?;
    let quasi = Schedule::new(first, freq);
    let first_period = quasi.after(f, issue)?;
    if regular > MAX_PERIODS || -first_period > MAX_PERIODS {
        return Err(invalid(f, "too many coupon periods"));
    }
    let (mut paid, mut accrued) = (0.0, 0.0);
    for k in first_period..=0 {
        let (lo, hi) = (quasi.at(f, k - 1)?, quasi.at(f, k)?);
        let length = period_days(lo, hi, freq, basis);
        let start = lo.max(issue);
        paid += days(start, hi, basis) / length;
        if settlement > lo {
            accrued += days(start, hi.min(settlement), basis) / length;
        }
    }
    let k = quasi.after(f, settlement)?;
    let (lo, hi) = (quasi.at(f, k - 1)?, quasi.at(f, k)?);
    let to_first = -k as f64 + days(settlement, hi, basis) / period_days(lo, hi, freq, basis);
    Ok(OddFirst {
        regular,
        paid,
        accrued,
        to_first,
    })
}

fn odd_first_price(o: &OddFirst, freq: f64, rate: f64, yld: f64, redemption: f64) -> f64 {
    let coupon = 100.0 * rate / freq;
    let v = 1.0 + yld / freq;
    let mut value =
        redemption / v.powf(o.regular as f64 + o.to_first) + coupon * o.paid / v.powf(o.to_first);
    for k in 1..=o.regular {
        value += coupon / v.powf(k as f64 + o.to_first);
    }
    value - coupon * o.accrued
}

/// `ODDF*(settlement, maturity, issue, first_coupon, rate, x, redemption,
/// frequency[, basis])` arguments.
fn odd_first_args(
    i: &Interp<'_>,
    env: &Env,
    f: &str,
    args: &[Expr],
) -> Result<(OddFirst, f64, f64, f64, f64)> {
    arity(f, args, 8, 9)?;
    let dates = (
        date(i, env, f, args, 0)?,
        date(i, env, f, args, 1)?,
        date(i, env, f, args, 2)?,
        date(i, env, f, args, 3)?,
    );
    let rate = finite(i, env, f, args, 4)?;
    let x = finite(i, env, f, args, 5)?;
    let redemption = finite(i, env, f, args, 6)?;
    let freq = frequency(i, env, f, args, 7)?;
    let basis = basis(i, env, f, args, 8)?;
    if rate < 0.0 {
        return Err(invalid(f, "rate cannot be negative"));
    }
    if redemption <= 0.0 {
        return Err(invalid(f, "redemption must be greater than 0"));
    }
    let o = odd_first(f, dates, freq, basis)?;
    Ok((o, freq as f64, rate, x, redemption))
}

/// `ODDFPRICE(settlement, maturity, issue, first_coupon, rate, yld,
/// redemption, frequency[, basis])`: price per $100 face value of a bond
/// with an odd first period.
fn oddfprice(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    let (o, freq, rate, yld, redemption) = odd_first_args(i, env, "ODDFPRICE", args)?;
    if yld < 0.0 {
        return Err(invalid("ODDFPRICE", "yld cannot be negative"));
    }
    real(
        "ODDFPRICE",
        odd_first_price(&o, freq, rate, yld, redemption),
    )
}

/// `ODDFYIELD(settlement, maturity, issue, first_coupon, rate, pr,
/// redemption, frequency[, basis])`: yield of a bond with an odd first
/// period (solved on `ODDFPRICE`).
fn oddfyield(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    let (o, freq, rate, pr, redemption) = odd_first_args(i, env, "ODDFYIELD", args)?;
    if pr <= 0.0 {
        return Err(invalid("ODDFYIELD", "pr must be greater than 0"));
    }
    let y = solve_yield("ODDFYIELD", freq, pr, |y| {
        odd_first_price(&o, freq, rate, y, redemption)
    })?;
    real("ODDFYIELD", y)
}

/// The quasi-coupon sums of a bond with an odd last period: `Σ DCᵢ/NLᵢ`
/// (days of each period up to maturity), `Σ Aᵢ/NLᵢ` (accrued at
/// settlement) and `Σ DSCᵢ/NLᵢ` (from settlement to maturity).
fn odd_last(
    f: &str,
    (settlement, maturity, last): (i64, i64, i64),
    freq: i64,
    basis: i64,
) -> Result<(f64, f64, f64)> {
    if !(maturity > settlement && settlement > last) {
        return Err(invalid(
            f,
            "the dates must satisfy maturity > settlement > last_interest",
        ));
    }
    let quasi = Schedule::new(last, freq);
    let (mut paid, mut accrued, mut remaining) = (0.0, 0.0, 0.0);
    for k in 1..=MAX_PERIODS {
        let lo = quasi.at(f, k - 1)?;
        if lo >= maturity {
            return Ok((paid, accrued, remaining));
        }
        let hi = quasi.at(f, k)?;
        let length = period_days(lo, hi, freq, basis);
        let end = hi.min(maturity);
        paid += days(lo, end, basis) / length;
        if settlement > lo {
            accrued += days(lo, hi.min(settlement), basis) / length;
        }
        if settlement < end {
            remaining += days(settlement.max(lo), end, basis) / length;
        }
    }
    Err(invalid(f, "too many coupon periods"))
}

/// The odd-last-period sums, the frequency, the coupon per period, the
/// price or yield argument and the redemption.
type OddLastArgs = ((f64, f64, f64), f64, f64, f64, f64);

/// `ODDL*(settlement, maturity, last_interest, rate, x, redemption,
/// frequency[, basis])` arguments.
fn odd_last_args(i: &Interp<'_>, env: &Env, f: &str, args: &[Expr]) -> Result<OddLastArgs> {
    arity(f, args, 7, 8)?;
    let dates = (
        date(i, env, f, args, 0)?,
        date(i, env, f, args, 1)?,
        date(i, env, f, args, 2)?,
    );
    let rate = finite(i, env, f, args, 3)?;
    let x = finite(i, env, f, args, 4)?;
    let redemption = finite(i, env, f, args, 5)?;
    let freq = frequency(i, env, f, args, 6)?;
    let basis = basis(i, env, f, args, 7)?;
    if rate < 0.0 {
        return Err(invalid(f, "rate cannot be negative"));
    }
    if redemption <= 0.0 {
        return Err(invalid(f, "redemption must be greater than 0"));
    }
    let sums = odd_last(f, dates, freq, basis)?;
    Ok((sums, freq as f64, 100.0 * rate / freq as f64, x, redemption))
}

/// `ODDLPRICE(settlement, maturity, last_interest, rate, yld, redemption,
/// frequency[, basis])`: price per $100 face value of a bond with an odd
/// last period.
fn oddlprice(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    let ((paid, accrued, remaining), freq, coupon, yld, redemption) =
        odd_last_args(i, env, "ODDLPRICE", args)?;
    if yld < 0.0 {
        return Err(invalid("ODDLPRICE", "yld cannot be negative"));
    }
    let value = (redemption + paid * coupon) / (1.0 + remaining * yld / freq) - accrued * coupon;
    real("ODDLPRICE", value)
}

/// `ODDLYIELD(settlement, maturity, last_interest, rate, pr, redemption,
/// frequency[, basis])`: yield of a bond with an odd last period.
fn oddlyield(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    let ((paid, accrued, remaining), freq, coupon, pr, redemption) =
        odd_last_args(i, env, "ODDLYIELD", args)?;
    if pr <= 0.0 {
        return Err(invalid("ODDLYIELD", "pr must be greater than 0"));
    }
    let cost = pr + accrued * coupon;
    let value = ((redemption + paid * coupon) - cost) / cost * freq / remaining;
    real("ODDLYIELD", value)
}

// ---- French depreciation ---------------------------------------------------

/// `AMOR*(cost, date_purchased, first_period, salvage, period, rate[,
/// basis])` arguments: cost, salvage, period, rate and the depreciation
/// of the first (partial) period at `rate`.
struct Amortization {
    cost: f64,
    salvage: f64,
    period: f64,
    rate: f64,
    first_years: f64,
}

fn amortization_args(i: &Interp<'_>, env: &Env, f: &str, args: &[Expr]) -> Result<Amortization> {
    arity(f, args, 6, 7)?;
    let cost = finite(i, env, f, args, 0)?;
    let purchased = date(i, env, f, args, 1)?;
    let first = date(i, env, f, args, 2)?;
    let salvage = finite(i, env, f, args, 3)?;
    let period = finite(i, env, f, args, 4)?.round();
    let rate = finite(i, env, f, args, 5)?;
    let basis = num_or(i, env, args, 6, 0.0)?.round();
    if cost < 0.0 {
        return Err(invalid(f, "cost cannot be negative"));
    }
    if purchased > first {
        return Err(invalid(f, "date_purchased must not be after first_period"));
    }
    if salvage < 0.0 || salvage > cost {
        return Err(invalid(f, "salvage must be between 0 and cost"));
    }
    if period < 0.0 {
        return Err(invalid(f, "period cannot be negative"));
    }
    if rate <= 0.0 {
        return Err(invalid(f, "rate must be greater than 0"));
    }
    if !(basis == 0.0 || basis == 1.0 || basis == 3.0 || basis == 4.0) {
        return Err(invalid(f, "basis must be 0, 1, 3 or 4"));
    }
    Ok(Amortization {
        cost,
        salvage,
        period,
        rate,
        first_years: year_frac(purchased, first, basis as i64),
    })
}

/// `AMORLINC(cost, date_purchased, first_period, salvage, period, rate[,
/// basis])`: linear depreciation in the French accounting system; the
/// first period is prorated and the last one takes what is left.
fn amorlinc(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    let a = amortization_args(i, env, "AMORLINC", args)?;
    let whole = a.cost * a.rate;
    let first = a.first_years * a.rate * a.cost;
    let depreciable = a.cost - a.salvage;
    let full = ((depreciable - first) / whole).trunc();
    let value = if a.period == 0.0 {
        first
    } else if a.period <= full {
        whole
    } else if a.period == full + 1.0 {
        (depreciable - whole * full - first).max(0.0)
    } else {
        0.0
    };
    real("AMORLINC", value)
}

/// `AMORDEGRC(cost, date_purchased, first_period, salvage, period, rate[,
/// basis])`: declining depreciation in the French accounting system. The
/// rate is multiplied by a coefficient of the asset's life (`1/rate`): 1.5
/// for 3 to 4 years, 2 for 5 to 6, 2.5 beyond. Amounts are rounded to
/// whole units; once the remaining value would fall below salvage, the
/// last two periods take half of what is left each.
fn amordegrc(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    const F: &str = "AMORDEGRC";
    let a = amortization_args(i, env, F, args)?;
    let life = 1.0 / a.rate;
    let between = |lo: f64, hi: f64| life > lo && life < hi;
    if between(0.0, 1.0) || between(1.0, 2.0) || between(2.0, 3.0) || between(4.0, 5.0) {
        return Err(invalid(F, "the asset's life (1/rate) is not supported"));
    }
    let coefficient = if life < 3.0 {
        1.0
    } else if life <= 4.0 {
        1.5
    } else if life <= 6.0 {
        2.0
    } else {
        2.5
    };
    let rate = a.rate * coefficient;
    let first = (a.first_years * rate * a.cost).round();
    if a.period == 0.0 {
        return real(F, first);
    }
    if a.period > MAX_DEPRECIATION_PERIODS as f64 {
        return Err(invalid(F, "period is too large"));
    }
    let mut book = a.cost - first;
    let mut left = book - a.salvage;
    let mut period = 1.0;
    loop {
        i.check_cancel()?;
        let dep = (rate * book).round();
        left -= dep;
        if left < 0.0 {
            let value = if a.period - period <= 1.0 {
                (book * 0.5).round()
            } else {
                0.0
            };
            return real(F, value);
        }
        if period >= a.period {
            return real(F, dep);
        }
        if dep == 0.0 {
            return real(F, 0.0);
        }
        book -= dep;
        period += 1.0;
    }
}

// ---- dated cash flows ------------------------------------------------------

/// The `(value, day)` cash flows of `F(table, values, dates, …)`: rows
/// whose value is BLANK are skipped; a BLANK date is an error.
fn cash_flows(i: &Interp<'_>, env: &Env, f: &str, args: &[Expr]) -> Result<Vec<(f64, i64)>> {
    let table = i.iter_table(env, arg(f, args, 0)?)?;
    let (values, dates) = (arg(f, args, 1)?, arg(f, args, 2)?);
    let mut flows = Vec::new();
    i.iterate(env, &table, |row, _| {
        let Some(value) = ops::to_f64(&i.scalar(row, values)?)? else {
            return Ok(true);
        };
        let us = ops::to_datetime(&i.scalar(row, dates)?)?
            .ok_or_else(|| invalid(f, "a cash flow has a BLANK date"))?;
        i.retain_bytes(std::mem::size_of::<(f64, i64)>())?;
        flows.push((value, day_of(us)));
        Ok(true)
    })?;
    Ok(flows)
}

/// The cash flows with their times in years (365 days) from the earliest.
fn timed(flows: &[(f64, i64)]) -> Vec<(f64, f64)> {
    let first = flows.iter().map(|&(_, d)| d).min().unwrap_or(0);
    flows
        .iter()
        .map(|&(v, d)| (v, (d - first) as f64 / 365.0))
        .collect()
}

/// `XNPV(table, values, dates, rate)`: net present value of cash flows at
/// the given dates, discounted to the earliest one (BLANK for no flows).
/// Like Power BI Desktop, a NaN `rate` gives NaN rather than an error.
fn xnpv(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    arity("XNPV", args, 4, 4)?;
    let rate = num(i, env, "XNPV", args, 3)?;
    if rate <= -1.0 {
        return Err(invalid("XNPV", "rate must be greater than -1"));
    }
    let flows = cash_flows(i, env, "XNPV", args)?;
    if flows.is_empty() {
        return ok(Value::Blank);
    }
    if rate.is_nan() {
        return ok(Value::Double(f64::NAN));
    }
    let base = 1.0 + rate;
    let value = timed(&flows)
        .iter()
        .map(|&(v, t)| v / base.powf(t))
        .sum::<f64>();
    real("XNPV", value)
}

/// `XIRR(table, values, dates[, guess = 0.1][, alternateResult])`: the
/// internal rate of return of cash flows at the given dates, found with
/// Desktop's sign walk from `guess` (see [`solve_irr`]); like Desktop, the
/// last digits depend on `guess`. Without a solution (or without both a
/// positive and a negative flow) it returns `alternateResult` when given,
/// else an error.
fn xirr(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    arity("XIRR", args, 3, 5)?;
    let flows = cash_flows(i, env, "XIRR", args)?;
    let guess = num_or(i, env, args, 3, 0.1)?;
    let solved = solve_irr(&timed(&flows), guess);
    match (solved, opt_arg(args, 4)) {
        (Some(r), _) => real("XIRR", r),
        (None, Some(alternate)) => ok(i.scalar(env, alternate)?),
        (None, None) => Err(DaxError::argument(
            "XIRR",
            "the iteration does not converge (the cash flows need a positive and a negative value)",
        )),
    }
}

/// Solves `Σ v·x^(-t) = 0` for `x = 1 + rate` the way Power BI Desktop does
/// (observed black-box, to the last few bits): a sign walk over the multiplier
/// `m` of `x = (1 + guess)·m` from `m = 1` with step `h = 1`, moving up while
/// the sum is non-negative and down otherwise, doubling `h` until the sign
/// first changes and halving it on every step after. The rate returned is the
/// latest point whose sign is opposite to the start's, once the relative
/// bracket width `2h/m` is below 1e-8 and the sum there is below 1e-8 times
/// the earliest flow.
fn solve_irr(flows: &[(f64, f64)], guess: f64) -> Option<f64> {
    if !flows.iter().any(|&(v, _)| v > 0.0) || !flows.iter().any(|&(v, _)| v < 0.0) {
        return None;
    }
    let x0 = 1.0 + guess;
    if !x0.is_finite() || x0 <= 0.0 {
        return None;
    }
    let sum = |m: f64| {
        let x = x0 * m;
        flows.iter().map(|&(v, t)| v * x.powf(-t)).sum::<f64>()
    };
    let earliest = flows
        .iter()
        .find(|&&(_, t)| t == 0.0)
        .map_or(0.0, |&(v, _)| v.abs());
    let scale = if earliest > 0.0 {
        earliest
    } else {
        flows.iter().map(|&(v, _)| v.abs()).fold(0.0, f64::max)
    };
    let tolerance = 1e-8 * scale;
    let (mut m, mut h, mut f) = (1.0_f64, 1.0_f64, sum(1.0));
    if f.is_nan() {
        return None;
    }
    let start = f >= 0.0;
    let mut expanding = true;
    let mut other: Option<(f64, f64)> = None;
    for _ in 0..XIRR_ITERATIONS {
        let up = f >= 0.0;
        let next = if up { m + h } else { m - h };
        if !next.is_finite() || x0 * next <= 0.0 {
            h /= 2.0;
            continue;
        }
        let value = sum(next);
        if value.is_nan() {
            h /= 2.0;
            continue;
        }
        let next_up = value >= 0.0;
        if expanding && next_up == up {
            h *= 2.0;
        } else {
            expanding = false;
            h /= 2.0;
        }
        (m, f) = (next, value);
        if next_up != start {
            other = Some((m, value));
        }
        if let Some((at, value)) = other
            && !expanding
            && 2.0 * h / m < 1e-8
            && value.abs() < tolerance
        {
            let r = x0 * at - 1.0;
            return (r.is_finite() && r > -1.0).then_some(r);
        }
    }
    None
}
