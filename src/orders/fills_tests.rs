use super::*;
use crate::contracts::SecurityType;
use crate::orders::{Execution, OptionExerciseType};

fn execution(execution_id: &str) -> ExecutionData {
    ExecutionData {
        request_id: Some(9001),
        execution: Execution {
            execution_id: execution_id.to_string(),
            shares: 3.0,
            price: 5812.25,
            ..Default::default()
        },
        ..Default::default()
    }
}

fn exercise(execution_id: &str) -> ExecutionData {
    let mut data = execution(execution_id);
    data.execution.option_exercise_type = OptionExerciseType::Exercise;
    data
}

fn combo(execution_id: &str) -> ExecutionData {
    let mut data = execution(execution_id);
    data.contract.security_type = Some(SecurityType::Spread);
    data
}

fn report(execution_id: &str, commission_and_fees: f64) -> CommissionAndFeesReport {
    CommissionAndFeesReport {
        execution_id: execution_id.to_string(),
        commission_and_fees,
        currency: "USD".to_string(),
        ..Default::default()
    }
}

fn exec_row(data: ExecutionData) -> Executions {
    Executions::ExecutionData(data)
}

fn report_row(execution_id: &str, commission_and_fees: f64) -> Executions {
    Executions::CommissionAndFeesReport(report(execution_id, commission_and_fees))
}

fn ids(executions: &[ExecutionData]) -> Vec<&str> {
    executions.iter().map(|data| data.execution.execution_id.as_str()).collect()
}

fn report_ids(reports: &[CommissionAndFeesReport]) -> Vec<&str> {
    reports.iter().map(|report| report.execution_id.as_str()).collect()
}

fn fill_ids(fills: &[Fill]) -> Vec<(&str, Option<f64>)> {
    fills
        .iter()
        .map(|fill| {
            (
                fill.execution.execution.execution_id.as_str(),
                fill.commission.as_ref().map(|report| report.commission_and_fees),
            )
        })
        .collect()
}

#[test]
fn expects_commission_report() {
    let mut lapse = execution("l1");
    lapse.execution.option_exercise_type = OptionExerciseType::Lapse;
    let cases = [
        ("ordinary fill", execution("e1"), true),
        ("option exercise", exercise("x1"), false),
        ("combo-level (BAG) execution", combo("b1"), false),
        ("lapse, unchecked", lapse, true),
    ];
    for (name, data, expected) in cases {
        assert_eq!(data.expects_commission_report(), expected, "{name}");
    }
}

struct Case {
    name: &'static str,
    rows: Vec<Executions>,
    fills: Vec<(&'static str, Option<f64>)>,
    unpaired_executions: Vec<&'static str>,
    unpaired_reports: Vec<&'static str>,
}

#[test]
fn pair_executions() {
    let cases = [
        Case {
            name: "empty reply",
            rows: vec![],
            fills: vec![],
            unpaired_executions: vec![],
            unpaired_reports: vec![],
        },
        Case {
            name: "reports after their executions, as TWS sends a reply",
            rows: vec![
                exec_row(execution("e1")),
                exec_row(execution("e2")),
                report_row("e1", 1.25),
                report_row("e2", 2.5),
            ],
            fills: vec![("e1", Some(1.25)), ("e2", Some(2.5))],
            unpaired_executions: vec![],
            unpaired_reports: vec![],
        },
        Case {
            name: "fills follow execution order, not report order",
            rows: vec![
                report_row("e2", 2.5),
                exec_row(execution("e1")),
                exec_row(execution("e2")),
                report_row("e1", 1.25),
            ],
            fills: vec![("e1", Some(1.25)), ("e2", Some(2.5))],
            unpaired_executions: vec![],
            unpaired_reports: vec![],
        },
        Case {
            name: "a fill that raced the request has no report yet",
            rows: vec![exec_row(execution("e1")), exec_row(execution("e2")), report_row("e1", 1.25)],
            fills: vec![("e1", Some(1.25))],
            unpaired_executions: vec!["e2"],
            unpaired_reports: vec![],
        },
        Case {
            name: "a report without its execution",
            rows: vec![
                report_row("r9", 0.5),
                exec_row(execution("e1")),
                report_row("e1", 1.25),
                report_row("r8", 0.75),
            ],
            fills: vec![("e1", Some(1.25))],
            unpaired_executions: vec![],
            unpaired_reports: vec!["r9", "r8"],
        },
        Case {
            name: "repeated execution and report are dropped",
            rows: vec![
                exec_row(execution("e1")),
                exec_row(execution("e1")),
                report_row("e1", 1.25),
                report_row("e1", 9.0),
            ],
            fills: vec![("e1", Some(1.25))],
            unpaired_executions: vec![],
            unpaired_reports: vec![],
        },
        Case {
            name: "combo fill: the BAG execution is a fill with no commission, its legs pair",
            rows: vec![
                exec_row(combo("c.01.01")),
                exec_row(execution("c.02.01")),
                exec_row(execution("c.03.01")),
                report_row("c.02.01", 2.16),
                report_row("c.03.01", 4.32),
            ],
            fills: vec![("c.01.01", None), ("c.02.01", Some(2.16)), ("c.03.01", Some(4.32))],
            unpaired_executions: vec![],
            unpaired_reports: vec![],
        },
        Case {
            name: "an exercise is a fill with no commission",
            rows: vec![exec_row(exercise("x1"))],
            fills: vec![("x1", None)],
            unpaired_executions: vec![],
            unpaired_reports: vec![],
        },
        Case {
            name: "a report for an execution that expects none still pairs",
            rows: vec![exec_row(exercise("x1")), report_row("x1", 0.25)],
            fills: vec![("x1", Some(0.25))],
            unpaired_executions: vec![],
            unpaired_reports: vec![],
        },
    ];
    for case in cases {
        let (fills, unpaired) = super::pair_executions(case.rows);
        assert_eq!(fill_ids(&fills), case.fills, "{}: fills", case.name);
        assert_eq!(ids(&unpaired.executions), case.unpaired_executions, "{}: unpaired executions", case.name);
        assert_eq!(report_ids(&unpaired.reports), case.unpaired_reports, "{}: unpaired reports", case.name);
    }
}

#[test]
fn pair_executions_keeps_each_row_whole() {
    let (fills, _) = super::pair_executions(vec![exec_row(execution("e1")), report_row("e1", 1.25)]);

    assert_eq!(
        fills,
        vec![Fill {
            execution: execution("e1"),
            commission: Some(report("e1", 1.25)),
        }]
    );
}
