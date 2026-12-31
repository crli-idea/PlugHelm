use plughelm_update::{plan::UpdatePlan, replace};
use std::{env, process};

fn main() {
    let mut args = env::args();
    let _ = args.next();
    if args.next().as_deref() != Some("--plan") { process::exit(2); }
    let Some(path) = args.next() else { process::exit(2); };
    let Ok(plan) = UpdatePlan::read(path.as_ref()) else { process::exit(3); };
    if replace::replace(&plan).is_err() { process::exit(4); }
}
