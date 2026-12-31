use crate::types::OutputFormat;
use anyhow::Result;
use serde_json::Value;
use std::io::Write;
use unicode_width::UnicodeWidthStr;

pub fn write_output(data: &Value, format: OutputFormat) -> Result<()> {
    match format {
        OutputFormat::Json => {
            let mut out = std::io::BufWriter::new(std::io::stdout().lock());
            serde_json::to_writer_pretty(&mut out, data)?;
            writeln!(out)?;
            out.flush()?;
        }
        OutputFormat::Table => {
            println!("{}", format_table(data));
        }
    }
    Ok(())
}

fn format_table(data: &Value) -> String {
    let rows = data
        .get("rows")
        .and_then(Value::as_array)
        .or_else(|| data.as_array())
        .map(Vec::as_slice)
        .unwrap_or_else(|| std::slice::from_ref(data));
    let mut columns = Vec::new();
    let mut seen = std::collections::HashSet::new();
    // 空结果只能从字段定义恢复表头。非空结果保持各驱动原有的首见顺序。
    if rows.is_empty() {
        columns.extend(
            data.get("fields")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str),
        );
        if columns.is_empty() {
            return String::new();
        }
    }
    for row in rows {
        if let Some(object) = row.as_object() {
            columns.extend(
                object
                    .keys()
                    .map(String::as_str)
                    .filter(|key| seen.insert(*key)),
            );
        } else if seen.insert("value") {
            columns.push("value");
        }
    }
    let widths: Vec<usize> = columns
        .iter()
        .map(|column| {
            let cell_width = rows
                .iter()
                .map(|row| cell(row, column).width())
                .max()
                .unwrap_or(0);
            column.width().max(cell_width)
        })
        .collect();
    let header = columns
        .iter()
        .enumerate()
        .map(|(i, c)| pad(c, widths[i]))
        .collect::<Vec<_>>()
        .join("  ");
    let divider = widths
        .iter()
        .map(|w| "-".repeat(*w))
        .collect::<Vec<_>>()
        .join("  ");
    let body = rows
        .iter()
        .map(|row| {
            columns
                .iter()
                .enumerate()
                .map(|(i, c)| pad(&cell(row, c), widths[i]))
                .collect::<Vec<_>>()
                .join("  ")
        })
        .collect::<Vec<_>>()
        .join("\n");
    if rows.is_empty() {
        [header, divider].join("\n")
    } else {
        [header, divider, body].join("\n")
    }
}

fn cell<'a>(row: &'a Value, column: &str) -> std::borrow::Cow<'a, str> {
    let value = if row.is_object() {
        row.get(column)
    } else {
        (column == "value").then_some(row)
    };
    match value {
        None | Some(Value::Null) => "".into(),
        Some(Value::String(value)) => value.as_str().into(),
        Some(value) => value.to_string().into(),
    }
}

/// 按显示宽度补空格：CJK 字符占两列，按字节或字符数都会错位。
fn pad(value: &str, width: usize) -> String {
    let used = value.width();
    if used >= width {
        return value.to_string();
    }
    format!("{value}{}", " ".repeat(width - used))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn tables_keep_empty_headers_order_and_mixed_rows() {
        assert_eq!(
            format_table(&json!({"rows":[], "fields":["列","x"]})),
            "列  x\n--  -"
        );
        assert_eq!(format_table(&json!({"rows":[]})), "");
        assert_eq!(
            format_table(&json!([1,{"a":"中","value":false},null])),
            "value  a \n-----  --\n1        \nfalse  中\n         "
        );
    }
}
