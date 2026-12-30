//! Financial functions without dates: annuities (`PMT`, `PV`, `FV`,
//! `NPER`, `RATE`, `IPMT`, `PPMT`, `ISPMT`, `CUMIPMT`, `CUMPRINC`),
//! depreciation (`SLN`, `SYD`, `DB`, `DDB`, `VDB`), interest-rate
//! conversions (`EFFECT`, `NOMINAL`, `RRI`, `PDURATION`) and fractional
//! dollar prices (`DOLLARDE`, `DOLLARFR`). The formulas and argument
//! checks follow Microsoft's DAX function reference; the functions with
//! dates are in the `securities` module.
//!
//! Sign conventions follow standard financial mathematics and Excel/DAX:
//! cash paid out (such as loan payments or investments) is represented by
//! negative numbers, while cash received (such as loan proceeds or returns)
//! is represented by positive numbers.
//!
//! Fundamental annuity relationship:
//!   `pv * (1 + rate)^nper + pmt * (1 + rate * type) * ((1 + rate)^nper - 1) / rate + fv = 0`
//!
//! For `rate = 0`:
//!   `pv + pmt * nper + fv = 0`
//!
//! A `NaN` or infinite number argument (`0/0`, `1/0`) is an error ("the
//! result is too large or too small"), as in Power BI Desktop, except where
//! Desktop returns a limit (`SLN` with an infinite life is 0, `RRI` with an
//! infinite `nper` or `pv` is 0 or −1).

use super::math::{R, finite, finite_or, invalid, num, num_or, real, too_large};
use super::{Builtin, arity, scalar_fn};
use crate::eval::context::Env;
use crate::eval::error::Result;
use crate::eval::interp::Interp;
use crate::syntax::Expr;

pub(super) const BUILTINS: &[Builtin] = &[
    scalar_fn("PMT", pmt),
    scalar_fn("PV", pv),
    scalar_fn("FV", fv),
    scalar_fn("NPER", nper),
    scalar_fn("RATE", rate),
    scalar_fn("IPMT", ipmt),
    scalar_fn("PPMT", ppmt),
    scalar_fn("ISPMT", ispmt),
    scalar_fn("CUMIPMT", cumipmt),
    scalar_fn("CUMPRINC", cumprinc),
    scalar_fn("SLN", sln),
    scalar_fn("SYD", syd),
    scalar_fn("DB", db),
    scalar_fn("DDB", ddb),
    scalar_fn("VDB", vdb),
    scalar_fn("EFFECT", effect),
    scalar_fn("NOMINAL", nominal),
    scalar_fn("RRI", rri),
    scalar_fn("PDURATION", pduration),
    scalar_fn("DOLLARDE", dollarde),
    scalar_fn("DOLLARFR", dollarfr),
];

/// Rounds, validates and extracts the `type` argument:
/// - 0 or omitted: payments due at the end of the period.
/// - 1: payments due at the beginning of the period.
fn payment_type(i: &Interp<'_>, env: &Env, f: &str, args: &[Expr], n: usize) -> Result<f64> {
    let t = num_or(i, env, args, n, 0.0)?.round();
    if t == 0.0 {
        Ok(0.0)
    } else if t == 1.0 {
        Ok(1.0)
    } else {
        Err(invalid(
            f,
            "type must be 0 (end of period) or 1 (beginning of period)",
        ))
    }
}

/// `(1 + rate)^nper` and `((1 + rate)^nper - 1) / rate` for a non-zero
/// `rate > -1`. Computed through `ln_1p`/`exp_m1` so that tiny rates (where
/// `1.0 + rate == 1.0`) still approach the zero-rate limits.
fn growth(rate: f64, nper: f64) -> (f64, f64) {
    let l = nper * rate.ln_1p();
    let annuity = if l == 0.0 { nper } else { l.exp_m1() / rate };
    (l.exp(), annuity)
}

/// `PMT(rate, nper, pv[, fv][, type])`: calculates payment for a loan
/// based on constant payments and a constant interest rate.
fn pmt(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    arity("PMT", args, 3, 5)?;
    let rate = num(i, env, "PMT", args, 0)?;
    let nper = num(i, env, "PMT", args, 1)?;
    let pv = num(i, env, "PMT", args, 2)?;
    let fv = num_or(i, env, args, 3, 0.0)?;
    let typ = payment_type(i, env, "PMT", args, 4)?;

    if !nper.is_finite() || nper < 1.0 {
        return Err(invalid("PMT", "nper must be finite and at least 1"));
    }
    if rate <= -1.0 {
        return Err(invalid("PMT", "rate must be greater than -1"));
    }

    let payment = payment(rate, nper, pv, fv, typ)
        .ok_or_else(|| invalid("PMT", "division by zero in annuity calculation"))?;
    real("PMT", payment)
}

/// The constant payment of an annuity (`None` when it does not exist);
/// `nper >= 1` and `rate > -1`.
fn payment(rate: f64, nper: f64, pv: f64, fv: f64, typ: f64) -> Option<f64> {
    if rate == 0.0 {
        return Some(-(pv + fv) / nper);
    }
    // Discount positive-rate cash flows to avoid overflowing the growth factor.
    let (numerator, annuity) = if rate > 0.0 {
        let (discount, annuity) = growth(rate, -nper);
        (pv + fv * discount, -annuity)
    } else {
        let (factor, annuity) = growth(rate, nper);
        (fv + pv * factor, annuity)
    };
    let denom = (1.0 + rate * typ) * annuity;
    (denom != 0.0).then(|| -numerator / denom)
}

/// The future value of an annuity; `rate > -1`.
fn future_value(rate: f64, nper: f64, pmt: f64, pv: f64, typ: f64) -> f64 {
    if rate == 0.0 {
        return -(pv + pmt * nper);
    }
    let (factor, annuity) = growth(rate, nper);
    -(pv * factor + pmt * (1.0 + rate * typ) * annuity)
}

/// `PV(rate, nper, pmt[, fv][, type])`: calculates present value of an annuity.
fn pv(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    arity("PV", args, 3, 5)?;
    let rate = num(i, env, "PV", args, 0)?;
    let nper = num(i, env, "PV", args, 1)?;
    let pmt_val = num(i, env, "PV", args, 2)?;
    let fv_val = num_or(i, env, args, 3, 0.0)?;
    let typ = payment_type(i, env, "PV", args, 4)?;

    if !nper.is_finite() || nper < 1.0 {
        return Err(invalid("PV", "nper must be finite and at least 1"));
    }
    if rate <= -1.0 {
        return Err(invalid("PV", "rate must be greater than -1"));
    }

    if rate == 0.0 {
        return real("PV", -(fv_val + pmt_val * nper));
    }

    if rate > 0.0 {
        let (discount, annuity) = growth(rate, -nper);
        let term = pmt_val * (1.0 + rate * typ) * -annuity;
        return real("PV", -(fv_val * discount + term));
    }

    let (factor, annuity) = growth(rate, nper);
    if factor == 0.0 {
        return Err(too_large("PV"));
    }
    let term = pmt_val * (1.0 + rate * typ) * annuity;
    real("PV", -(fv_val + term) / factor)
}

/// `FV(rate, nper, pmt[, pv][, type])`: calculates future value of an investment.
fn fv(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    arity("FV", args, 3, 5)?;
    let rate = num(i, env, "FV", args, 0)?;
    let nper = num(i, env, "FV", args, 1)?;
    let pmt_val = num(i, env, "FV", args, 2)?;
    let pv_val = num_or(i, env, args, 3, 0.0)?;
    let typ = payment_type(i, env, "FV", args, 4)?;

    if !nper.is_finite() || nper < 1.0 {
        return Err(invalid("FV", "nper must be finite and at least 1"));
    }
    if rate <= -1.0 {
        return Err(invalid("FV", "rate must be greater than -1"));
    }

    real("FV", future_value(rate, nper, pmt_val, pv_val, typ))
}

/// `NPER(rate, pmt, pv[, fv][, type])`: returns the number of periods for an investment.
fn nper(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    arity("NPER", args, 3, 5)?;
    let rate = num(i, env, "NPER", args, 0)?;
    let pmt_val = num(i, env, "NPER", args, 1)?;
    let pv_val = num(i, env, "NPER", args, 2)?;
    let fv_val = num_or(i, env, args, 3, 0.0)?;
    let typ = payment_type(i, env, "NPER", args, 4)?;

    if rate <= -1.0 {
        return Err(invalid("NPER", "rate must be greater than -1"));
    }

    if rate == 0.0 {
        if pmt_val == 0.0 {
            if pv_val + fv_val == 0.0 {
                return real("NPER", 0.0);
            }
            return Err(invalid("NPER", "payment cannot be zero when rate is zero"));
        }
        return real("NPER", -(pv_val + fv_val) / pmt_val);
    }

    let p_star = pmt_val * (1.0 + rate * typ);
    let den = p_star + rate * pv_val;

    if den == 0.0 {
        return Err(invalid("NPER", "cannot divide by zero"));
    }

    let numerator = p_star - rate * fv_val;
    if !numerator.is_finite() || !den.is_finite() {
        return Err(too_large("NPER"));
    }
    if numerator == 0.0 || numerator.is_sign_positive() != den.is_sign_positive() {
        return Err(invalid("NPER", "cash flows cannot satisfy target"));
    }

    // ln_1p keeps ratios near 1 accurate; separate logs avoid cancellation near 0.
    let x = -rate * (pv_val + fv_val) / den;
    let log_ratio = if x.abs() < 0.5 {
        x.ln_1p()
    } else {
        numerator.abs().ln() - den.abs().ln()
    };
    real("NPER", log_ratio / rate.ln_1p())
}

/// Iterations `RATE` may take to converge (as documented).
const RATE_ITERATIONS: usize = 20;

/// Convergence tolerance of `RATE` (as documented).
const RATE_TOLERANCE: f64 = 1e-7;

/// Upper bound on the periods the period-by-period functions (`CUMIPMT`,
/// `CUMPRINC`, `VDB`) walk through.
const MAX_PERIODS: f64 = 1_000_000.0;

/// The annuity equation `pv·(1+r)^n + pmt·(1+r·type)·((1+r)^n − 1)/r + fv`
/// and its derivative in `r`, for `r > -1`.
fn annuity_equation(rate: f64, nper: f64, pmt: f64, pv: f64, fv: f64, typ: f64) -> (f64, f64) {
    let (factor, annuity) = if rate == 0.0 {
        (1.0, nper)
    } else {
        growth(rate, nper)
    };
    let value = pv * factor + pmt * (1.0 + rate * typ) * annuity + fv;
    // d/dr of ((1+r)^n − 1)/r, with its limit n(n−1)/2 at r = 0.
    let d_annuity = if rate.abs() < 1e-10 {
        nper * (nper - 1.0) / 2.0
    } else {
        (nper * factor / (1.0 + rate) - annuity) / rate
    };
    let slope = pv * nper * factor / (1.0 + rate)
        + pmt * typ * annuity
        + pmt * (1.0 + rate * typ) * d_annuity;
    (value, slope)
}

/// `RATE(nper, pmt, pv[, fv][, type][, guess = 0.1])`: the interest rate
/// per period of an annuity, found with Newton's method from `guess`; an
/// error when it does not converge within 0.0000001 after 20 iterations.
fn rate(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    arity("RATE", args, 3, 6)?;
    let nper = num(i, env, "RATE", args, 0)?;
    let pmt_val = num(i, env, "RATE", args, 1)?;
    let pv_val = num(i, env, "RATE", args, 2)?;
    let fv_val = num_or(i, env, args, 3, 0.0)?;
    let typ = payment_type(i, env, "RATE", args, 4)?;
    let guess = num_or(i, env, args, 5, 0.1)?;
    if !nper.is_finite() || nper <= 0.0 {
        return Err(invalid("RATE", "nper must be greater than 0"));
    }
    let no_convergence = || invalid("RATE", "the iteration does not converge");
    let mut r = guess;
    let mut converged = false;
    // After convergence a few more steps reach full precision.
    let mut polish = 0;
    for _ in 0..RATE_ITERATIONS + 4 {
        if !r.is_finite() || r <= -1.0 {
            return Err(no_convergence());
        }
        let (value, slope) = annuity_equation(r, nper, pmt_val, pv_val, fv_val, typ);
        if !value.is_finite() || !slope.is_finite() || slope == 0.0 {
            break;
        }
        let next = r - value / slope;
        let delta = (next - r).abs();
        r = next;
        if converged {
            polish += 1;
            if delta <= 1e-15 * r.abs().max(1.0) || polish >= 4 {
                break;
            }
        } else if delta < RATE_TOLERANCE {
            converged = true;
        }
    }
    if !converged || !r.is_finite() || r <= -1.0 {
        return Err(no_convergence());
    }
    real("RATE", r)
}

/// Common checks of `IPMT`/`PPMT` (finite arguments).
fn period_args(f: &str, rate: f64, per: f64, nper: f64) -> Result<()> {
    if nper < 1.0 {
        return Err(invalid(f, "nper must be at least 1"));
    }
    if !(1.0..=nper).contains(&per) {
        return Err(invalid(f, "per must be between 1 and nper"));
    }
    if rate <= -1.0 {
        return Err(invalid(f, "rate must be greater than -1"));
    }
    Ok(())
}

/// The interest part of the payment after `paid` periods, with `left`
/// periods (this one included) to go (`None` when there is no payment).
fn interest_payment(
    rate: f64,
    nper: f64,
    paid: f64,
    left: f64,
    pv: f64,
    fv: f64,
    typ: f64,
) -> Option<f64> {
    let pmt = payment(rate, nper, pv, fv, typ)?;
    if typ == 1.0 && paid == 0.0 {
        return Some(0.0);
    }
    let mut balance = future_value(rate, paid, pmt, pv, typ);
    if !balance.is_finite() && rate > 0.0 {
        // The growth over the periods paid overflows: the balance is also
        // the value of the payments left and `fv`, discounted.
        let (discount, annuity) = growth(rate, -left);
        balance = fv * discount - pmt * (1.0 + rate * typ) * annuity;
    }
    let interest = balance * rate;
    Some(if typ == 1.0 {
        interest / (1.0 + rate)
    } else {
        interest
    })
}

/// `IPMT(rate, per, nper, pv[, fv][, type])`: the interest paid in period
/// `per` of an annuity.
fn ipmt(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    arity("IPMT", args, 4, 6)?;
    let rate = finite(i, env, "IPMT", args, 0)?;
    let per = finite(i, env, "IPMT", args, 1)?;
    let nper = finite(i, env, "IPMT", args, 2)?;
    let pv_val = finite(i, env, "IPMT", args, 3)?;
    let fv_val = finite_or(i, env, "IPMT", args, 4, 0.0)?;
    let typ = payment_type(i, env, "IPMT", args, 5)?;
    period_args("IPMT", rate, per, nper)?;
    let interest = interest_payment(rate, nper, per - 1.0, nper - per + 1.0, pv_val, fv_val, typ)
        .ok_or_else(|| invalid("IPMT", "division by zero in annuity calculation"))?;
    real("IPMT", interest)
}

/// `PPMT(rate, per, nper, pv[, fv][, type])`: the principal paid in period
/// `per` of an annuity (`PMT − IPMT`).
fn ppmt(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    arity("PPMT", args, 4, 6)?;
    let rate = finite(i, env, "PPMT", args, 0)?;
    let per = finite(i, env, "PPMT", args, 1)?;
    let nper = finite(i, env, "PPMT", args, 2)?;
    let pv_val = finite(i, env, "PPMT", args, 3)?;
    let fv_val = finite_or(i, env, "PPMT", args, 4, 0.0)?;
    let typ = payment_type(i, env, "PPMT", args, 5)?;
    period_args("PPMT", rate, per, nper)?;
    let bad = || invalid("PPMT", "division by zero in annuity calculation");
    let pmt = payment(rate, nper, pv_val, fv_val, typ).ok_or_else(bad)?;
    let interest = interest_payment(rate, nper, per - 1.0, nper - per + 1.0, pv_val, fv_val, typ)
        .ok_or_else(bad)?;
    real("PPMT", pmt - interest)
}

/// `ISPMT(rate, per, nper, pv)`: the interest paid in period `per`
/// (counted from 0) of a loan with even principal payments.
fn ispmt(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    arity("ISPMT", args, 4, 4)?;
    let rate = finite(i, env, "ISPMT", args, 0)?;
    let per = finite(i, env, "ISPMT", args, 1)?;
    let nper = finite(i, env, "ISPMT", args, 2)?;
    let pv_val = finite(i, env, "ISPMT", args, 3)?;
    if nper == 0.0 {
        return Err(invalid("ISPMT", "nper cannot be 0"));
    }
    real("ISPMT", pv_val * rate * (per / nper - 1.0))
}

/// `CUMIPMT`/`CUMPRINC(rate, nper, pv, start_period, end_period, type)`:
/// the interest (or principal) paid from `start_period` to `end_period`
/// (both rounded to whole periods).
fn cumulative(i: &Interp<'_>, env: &Env, args: &[Expr], f: &str, principal: bool) -> R {
    arity(f, args, 6, 6)?;
    let rate = finite(i, env, f, args, 0)?;
    let nper = finite(i, env, f, args, 1)?;
    let pv_val = finite(i, env, f, args, 2)?;
    let start = finite(i, env, f, args, 3)?.round();
    let end = finite(i, env, f, args, 4)?.round();
    let typ = payment_type(i, env, f, args, 5)?;
    if rate <= 0.0 {
        return Err(invalid(f, "rate must be greater than 0"));
    }
    if nper < 1.0 {
        return Err(invalid(f, "nper must be at least 1"));
    }
    if pv_val <= 0.0 {
        return Err(invalid(f, "pv must be greater than 0"));
    }
    if start < 1.0 || start > end || end > nper {
        return Err(invalid(
            f,
            "the periods must satisfy 1 <= start_period <= end_period <= nper",
        ));
    }
    if end - start >= MAX_PERIODS {
        return Err(invalid(f, "too many periods"));
    }
    let bad = || invalid(f, "division by zero in annuity calculation");
    let pmt = payment(rate, nper, pv_val, 0.0, typ).ok_or_else(bad)?;
    let mut total = 0.0;
    // Count with integers: past 2^53 adding 1.0 to a period may not move it,
    // while `nper − start` (close numbers) is exact.
    let span = (end - start) as u64;
    let left = nper - start + 1.0;
    for k in 0..=span {
        i.check_cancel()?;
        let k = k as f64;
        let interest = interest_payment(rate, nper, start - 1.0 + k, left - k, pv_val, 0.0, typ)
            .ok_or_else(bad)?;
        total += if principal { pmt - interest } else { interest };
    }
    real(f, total)
}

fn cumipmt(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    cumulative(i, env, args, "CUMIPMT", false)
}

fn cumprinc(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    cumulative(i, env, args, "CUMPRINC", true)
}

/// `SLN(cost, salvage, life)`: straight-line depreciation for one period.
fn sln(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    arity("SLN", args, 3, 3)?;
    let cost = num(i, env, "SLN", args, 0)?;
    let salvage = num(i, env, "SLN", args, 1)?;
    let life = num(i, env, "SLN", args, 2)?;
    if life == 0.0 {
        return Err(invalid("SLN", "life cannot be 0"));
    }
    real("SLN", (cost - salvage) / life)
}

/// `SYD(cost, salvage, life, per)`: sum-of-years' digits depreciation.
fn syd(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    arity("SYD", args, 4, 4)?;
    let cost = finite(i, env, "SYD", args, 0)?;
    let salvage = finite(i, env, "SYD", args, 1)?;
    let life = finite(i, env, "SYD", args, 2)?;
    let per = finite(i, env, "SYD", args, 3)?;
    if life < 1.0 {
        return Err(invalid("SYD", "life must be at least 1"));
    }
    if !(1.0..=life).contains(&per) {
        return Err(invalid("SYD", "per must be between 1 and life"));
    }
    real(
        "SYD",
        (cost - salvage) * (life - per + 1.0) * 2.0 / (life * (life + 1.0)),
    )
}

/// `DB(cost, salvage, life, period[, month = 12])`: fixed-declining
/// balance depreciation at `1 − (salvage/cost)^(1/life)` rounded to three
/// decimals; the first period covers `month` months and, when it is
/// shorter than a year, period `life + 1` the rest.
fn db(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    arity("DB", args, 4, 5)?;
    let cost = finite(i, env, "DB", args, 0)?;
    let salvage = finite(i, env, "DB", args, 1)?;
    let life = finite(i, env, "DB", args, 2)?;
    let period = finite(i, env, "DB", args, 3)?.round();
    let month = finite_or(i, env, "DB", args, 4, 12.0)?.round();
    if cost < 0.0 || salvage < 0.0 {
        return Err(invalid("DB", "cost and salvage cannot be negative"));
    }
    if life < 1.0 {
        return Err(invalid("DB", "life must be at least 1"));
    }
    if !(1.0..=12.0).contains(&month) {
        return Err(invalid("DB", "month must be between 1 and 12"));
    }
    let last = if month < 12.0 { life + 1.0 } else { life };
    if !(1.0..=last).contains(&period) {
        return Err(invalid("DB", "period must be between 1 and life"));
    }
    if cost == 0.0 {
        return real("DB", 0.0);
    }
    let rate = ((1.0 - (salvage / cost).powf(1.0 / life)) * 1000.0).round() / 1000.0;
    let first = cost * rate * month / 12.0;
    if period == 1.0 {
        return real("DB", first);
    }
    let book = (cost - first) * (1.0 - rate).powf(period - 2.0);
    if period > life {
        real("DB", book * rate * (12.0 - month) / 12.0)
    } else {
        real("DB", book * rate)
    }
}

/// `DDB(cost, salvage, life, period[, factor = 2])`: double-declining
/// balance depreciation; the book value never falls below `salvage`. The
/// period is rounded half away from zero, as Power BI Desktop does.
fn ddb(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    arity("DDB", args, 4, 5)?;
    let cost = finite(i, env, "DDB", args, 0)?;
    let salvage = finite(i, env, "DDB", args, 1)?;
    let life = finite(i, env, "DDB", args, 2)?;
    let period = finite(i, env, "DDB", args, 3)?.round();
    let factor = finite_or(i, env, "DDB", args, 4, 2.0)?;
    if cost < 0.0 || salvage < 0.0 {
        return Err(invalid("DDB", "cost and salvage cannot be negative"));
    }
    if life <= 0.0 {
        return Err(invalid("DDB", "life must be greater than 0"));
    }
    if !(1.0..=life).contains(&period) {
        return Err(invalid("DDB", "period must be between 1 and life"));
    }
    if factor <= 0.0 {
        return Err(invalid("DDB", "factor must be greater than 0"));
    }
    let rate = factor / life;
    let (before, after) = if rate >= 1.0 {
        (if period == 1.0 { cost } else { 0.0 }, 0.0)
    } else {
        (
            cost * (1.0 - rate).powf(period - 1.0),
            cost * (1.0 - rate).powf(period),
        )
    };
    real("DDB", (before - after.max(salvage)).max(0.0))
}

/// `VDB(cost, salvage, life, start_period, end_period[, factor = 2][,
/// no_switch = FALSE])`: declining-balance depreciation between two
/// (possibly fractional) periods, switching to straight-line once that is
/// larger unless `no_switch`.
fn vdb(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    arity("VDB", args, 5, 7)?;
    let cost = finite(i, env, "VDB", args, 0)?;
    let salvage = finite(i, env, "VDB", args, 1)?;
    let life = finite(i, env, "VDB", args, 2)?;
    let start = finite(i, env, "VDB", args, 3)?;
    let end = finite(i, env, "VDB", args, 4)?;
    let factor = finite_or(i, env, "VDB", args, 5, 2.0)?;
    let no_switch = match super::opt_arg(args, 6) {
        Some(e) => crate::eval::ops::is_true(&i.scalar(env, e)?)?,
        None => false,
    };
    if cost < 0.0 || salvage < 0.0 {
        return Err(invalid("VDB", "cost and salvage cannot be negative"));
    }
    if life < 1.0 {
        return Err(invalid("VDB", "life must be at least 1"));
    }
    if start < 0.0 || start > end || end > life {
        return Err(invalid(
            "VDB",
            "the periods must satisfy 0 <= start_period <= end_period <= life",
        ));
    }
    if factor < 0.0 {
        return Err(invalid("VDB", "factor cannot be negative"));
    }
    if end > MAX_PERIODS {
        return Err(invalid("VDB", "too many periods"));
    }
    let rate = factor / life;
    let (mut book, mut total) = (cost, 0.0);
    let mut straight_line: Option<f64> = None;
    let mut period = 1.0;
    while period - 1.0 < end {
        i.check_cancel()?;
        let left = (book - salvage).max(0.0);
        let declining = (book * rate).min(left).max(0.0);
        let dep = match straight_line {
            Some(sl) => sl.min(left),
            None if no_switch => declining,
            None => {
                let sl = left / (life - period + 1.0);
                if sl > declining {
                    straight_line = Some(sl);
                    sl.min(left)
                } else {
                    declining
                }
            }
        };
        let overlap = (end.min(period) - start.max(period - 1.0)).max(0.0);
        total += dep * overlap;
        book -= dep;
        period += 1.0;
    }
    real("VDB", total)
}

/// Number of compounding periods per year: rounded half away from zero (as
/// Power BI Desktop does), at least 1.
fn periods_per_year(i: &Interp<'_>, env: &Env, f: &str, args: &[Expr], n: usize) -> Result<f64> {
    let npery = finite(i, env, f, args, n)?.round();
    if npery < 1.0 {
        return Err(invalid(f, "npery must be at least 1"));
    }
    Ok(npery)
}

/// `base^n` for a whole `n ≥ 1` by right-to-left binary exponentiation,
/// which reproduces Desktop's last bits for `EFFECT`; beyond 2^53 (where
/// `base` rounds to 1 for any finite rate) it falls back to `powf`.
fn whole_power(mut base: f64, n: f64) -> f64 {
    if n > 9_007_199_254_740_992.0 {
        return base.powf(n);
    }
    let mut n = n as u64;
    let mut result = 1.0;
    loop {
        if n & 1 == 1 {
            result *= base;
        }
        n >>= 1;
        if n == 0 {
            return result;
        }
        base *= base;
    }
}

/// `EFFECT(nominal_rate, npery)`: the effective annual rate.
fn effect(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    arity("EFFECT", args, 2, 2)?;
    let nominal = finite(i, env, "EFFECT", args, 0)?;
    let npery = periods_per_year(i, env, "EFFECT", args, 1)?;
    if nominal <= 0.0 {
        return Err(invalid("EFFECT", "nominal_rate must be greater than 0"));
    }
    real("EFFECT", whole_power(1.0 + nominal / npery, npery) - 1.0)
}

/// `NOMINAL(effect_rate, npery)`: the nominal annual rate.
fn nominal(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    arity("NOMINAL", args, 2, 2)?;
    let effective = finite(i, env, "NOMINAL", args, 0)?;
    let npery = periods_per_year(i, env, "NOMINAL", args, 1)?;
    if effective <= 0.0 {
        return Err(invalid("NOMINAL", "effect_rate must be greater than 0"));
    }
    real(
        "NOMINAL",
        npery * ((1.0 + effective).powf(1.0 / npery) - 1.0),
    )
}

/// `RRI(nper, pv, fv)`: the equivalent interest rate for the growth of an
/// investment. Like Power BI Desktop, it accepts an infinite `nper` or `pv`
/// (the result tends to 0 or −1) but not `pv` and `fv` of opposite signs.
fn rri(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    arity("RRI", args, 3, 3)?;
    let nper = num(i, env, "RRI", args, 0)?;
    let pv_val = num(i, env, "RRI", args, 1)?;
    let fv_val = num(i, env, "RRI", args, 2)?;
    if nper.is_nan() || nper <= 0.0 {
        return Err(invalid("RRI", "nper must be greater than 0"));
    }
    if (pv_val < 0.0 && fv_val > 0.0) || (pv_val > 0.0 && fv_val < 0.0) {
        return Err(invalid("RRI", "pv and fv cannot have opposite signs"));
    }
    real("RRI", (fv_val / pv_val).powf(1.0 / nper) - 1.0)
}

/// `PDURATION(rate, pv, fv)`: the number of periods for an investment to
/// grow from `pv` to `fv`.
fn pduration(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    arity("PDURATION", args, 3, 3)?;
    let rate = finite(i, env, "PDURATION", args, 0)?;
    let pv_val = finite(i, env, "PDURATION", args, 1)?;
    let fv_val = finite(i, env, "PDURATION", args, 2)?;
    if rate <= 0.0 || pv_val <= 0.0 || fv_val <= 0.0 {
        return Err(invalid(
            "PDURATION",
            "rate, pv and fv must be greater than 0",
        ));
    }
    real("PDURATION", (fv_val.ln() - pv_val.ln()) / rate.ln_1p())
}

/// The denominator of a fractional dollar price (truncated, at least 1)
/// and the smallest power of ten not below it.
fn fraction_arg(i: &Interp<'_>, env: &Env, f: &str, args: &[Expr]) -> Result<(f64, f64)> {
    let fraction = num(i, env, f, args, 1)?.trunc();
    if !fraction.is_finite() || fraction < 1.0 {
        return Err(invalid(f, "fraction must be at least 1"));
    }
    let mut power = 1.0;
    while power < fraction {
        power *= 10.0;
    }
    Ok((fraction, power))
}

/// `DOLLARDE(fractional_dollar, fraction)`: a price written as an integer
/// part and a fraction (`1.02` with 16 = 1 2/16) as a decimal number.
fn dollarde(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    arity("DOLLARDE", args, 2, 2)?;
    let dollar = num(i, env, "DOLLARDE", args, 0)?;
    let (fraction, power) = fraction_arg(i, env, "DOLLARDE", args)?;
    let whole = dollar.trunc();
    real("DOLLARDE", whole + (dollar - whole) * power / fraction)
}

/// `DOLLARFR(decimal_dollar, fraction)`: the inverse of `DOLLARDE`.
fn dollarfr(i: &Interp<'_>, env: &Env, args: &[Expr]) -> R {
    arity("DOLLARFR", args, 2, 2)?;
    let dollar = num(i, env, "DOLLARFR", args, 0)?;
    let (fraction, power) = fraction_arg(i, env, "DOLLARFR", args)?;
    let whole = dollar.trunc();
    real("DOLLARFR", whole + (dollar - whole) * fraction / power)
}
