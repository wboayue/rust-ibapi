use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use super::{CommissionAndFeesReport, ExecutionData, Executions, OptionExerciseType};
use crate::contracts::SecurityType;

impl ExecutionData {
    /// Whether TWS sends a [`CommissionAndFeesReport`] for this execution.
    ///
    /// `false` for:
    /// - a combo-level execution (contract `security_type` [`SecurityType::Spread`], wire
    ///   `BAG`): only the leg executions get a report, live or in `executions` (live
    ///   2026-11-23, paper TWS, server 223; `docs/wire-facts/orders.md`, "Combo (BAG)
    ///   executions and commissions").
    /// - an option exercise ([`OptionExerciseType::Exercise`]): TWS sent no report for either
    ///   execution of an exercise, within 40 s or from `executions` later the same day (live
    ///   2026-11-13, paper TWS, server 223; "`exercise_options` replies").
    ///
    /// `true` for every other execution. Lapses, assignments and the other exercise types
    /// have not been checked.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::contracts::{Contract, SecurityType};
    /// use ibapi::orders::{Execution, ExecutionData, OptionExerciseType};
    ///
    /// let exercise = ExecutionData {
    ///     execution: Execution { option_exercise_type: OptionExerciseType::Exercise, ..Default::default() },
    ///     ..Default::default()
    /// };
    /// assert!(!exercise.expects_commission_report());
    ///
    /// let combo = ExecutionData {
    ///     contract: Contract { security_type: Some(SecurityType::Spread), ..Default::default() },
    ///     ..Default::default()
    /// };
    /// assert!(!combo.expects_commission_report());
    /// assert!(ExecutionData::default().expects_commission_report());
    /// ```
    pub fn expects_commission_report(&self) -> bool {
        self.contract.security_type != Some(SecurityType::Spread) && self.execution.option_exercise_type != OptionExerciseType::Exercise
    }
}

/// An execution with its commission report, joined by `execution_id`.
///
/// Built by [`pair_executions`].
///
/// # Examples
///
/// ```
/// use ibapi::orders::{CommissionAndFeesReport, Execution, ExecutionData, Fill};
///
/// let fill = Fill {
///     execution: ExecutionData {
///         execution: Execution { execution_id: "0000e1a7.0001.01".to_string(), shares: 100.0, ..Default::default() },
///         ..Default::default()
///     },
///     commission: Some(CommissionAndFeesReport { execution_id: "0000e1a7.0001.01".to_string(), commission_and_fees: 1.25, ..Default::default() }),
/// };
/// let fees = fill.commission.as_ref().map(|report| report.commission_and_fees);
/// println!("{} shares, commissions and fees {fees:?}", fill.execution.execution.shares);
/// ```
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fill {
    /// The execution and its contract.
    pub execution: ExecutionData,
    /// The execution's commission report. `None` only for an execution TWS sends no report
    /// for (see [`ExecutionData::expects_commission_report`]).
    pub commission: Option<CommissionAndFeesReport>,
}

/// The rows of an [`executions`](crate::Client::executions) reply that found no partner, in
/// reply order.
///
/// Returned by [`pair_executions`].
///
/// # Examples
///
/// ```
/// use ibapi::orders::{pair_executions, Executions};
///
/// let rows: Vec<Executions> = Vec::new(); // an executions() reply, read to its end
/// let (_fills, unpaired) = pair_executions(rows);
/// for execution in &unpaired.executions {
///     println!("no commission report yet for {}", execution.execution.execution_id);
/// }
/// for report in &unpaired.reports {
///     println!("commission report without its execution: {}", report.execution_id);
/// }
/// ```
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Unpaired {
    /// Executions that expect a report and had none in the reply. The usual cause is a fill
    /// so recent that the reply was built between the execution and its report: TWS then
    /// sends the report on its own after the reply's end marker. Read the reply again to
    /// pick it up.
    pub executions: Vec<ExecutionData>,
    /// Reports whose execution was not in the reply.
    pub reports: Vec<CommissionAndFeesReport>,
}

/// Joins the rows of one [`executions`](crate::Client::executions) reply into fills.
///
/// Returns the fills, in the order their executions appear in the reply, and the rows that
/// found no partner. An execution that [expects no report](ExecutionData::expects_commission_report)
/// and has none in the reply is a fill with no commission. A repeated execution or report is
/// dropped and the first in the reply kept; a corrected report reusing an `execution_id` has
/// not been seen live.
///
/// Pass the whole reply: read it with `collect_to_end_within`, which fails rather than return
/// a partial reply. A reply carries a report for each execution it lists before its end
/// marker, except for a fill that raced the request (see [`Unpaired::executions`]).
///
/// It pairs one reply. On `place_order` and `order_update_stream`, a map keyed by
/// `execution_id` joins a fill with its report. If the first fee is `-1.0`, the stream
/// can also deliver a later report with a different fee. Callers decide how long to
/// wait and how to handle a fee of `-1.0`.
///
/// # Examples
///
/// ```no_run
/// # #[cfg(feature = "async")]
/// # async fn run(client: &ibapi::Client) -> Result<(), ibapi::Error> {
/// use ibapi::orders::{pair_executions, ExecutionFilter};
/// use std::time::Duration;
///
/// let mut subscription = client.executions(ExecutionFilter::default()).await?;
/// let rows = subscription.collect_to_end_within(Duration::from_secs(10)).await?;
///
/// let (fills, unpaired) = pair_executions(rows);
/// for fill in &fills {
///     let fees = fill.commission.as_ref().map(|report| report.commission_and_fees);
///     println!("{} {} @ {}: {fees:?}", fill.execution.contract.symbol, fill.execution.execution.shares, fill.execution.execution.price);
/// }
/// println!("{} without a report, {} reports without an execution", unpaired.executions.len(), unpaired.reports.len());
/// # Ok(())
/// # }
/// ```
pub fn pair_executions(rows: impl IntoIterator<Item = Executions>) -> (Vec<Fill>, Unpaired) {
    let mut executions: Vec<ExecutionData> = Vec::new();
    let mut execution_ids: HashSet<String> = HashSet::new();
    // Reports in reply order; a paired one is taken out, so the rest are Unpaired::reports.
    let mut reports: Vec<Option<CommissionAndFeesReport>> = Vec::new();
    let mut report_index: HashMap<String, usize> = HashMap::new();
    for row in rows {
        match row {
            Executions::ExecutionData(execution) => {
                if execution_ids.insert(execution.execution.execution_id.clone()) {
                    executions.push(execution);
                }
            }
            Executions::CommissionAndFeesReport(report) => {
                if !report_index.contains_key(&report.execution_id) {
                    report_index.insert(report.execution_id.clone(), reports.len());
                    reports.push(Some(report));
                }
            }
        }
    }

    let mut fills = Vec::new();
    let mut unpaired = Unpaired::default();
    for execution in executions {
        let report = report_index
            .get(&execution.execution.execution_id)
            .and_then(|&index| reports[index].take());
        match report {
            Some(report) => fills.push(Fill {
                execution,
                commission: Some(report),
            }),
            None if !execution.expects_commission_report() => fills.push(Fill { execution, commission: None }),
            None => unpaired.executions.push(execution),
        }
    }
    unpaired.reports = reports.into_iter().flatten().collect();
    (fills, unpaired)
}

#[cfg(test)]
#[path = "fills_tests.rs"]
mod tests;
