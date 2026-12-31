//! JSON 查询的分批传输。每个中间帧是行数组，最终帧沿用原来的响应对象。
//! 对端没有声明支持时不发中间帧。查询失败、传输中断时，已收的行绝不写到 stdout。
use crate::types::QueryResult;
use anyhow::{ensure, Result};
use serde_json::Value;
use std::fs::File;
use std::io::{Seek, Write};
use tokio::io::{AsyncWrite, AsyncWriteExt};

pub type Sink<'a> = &'a mut (dyn AsyncWrite + Send + Unpin);
const ROWS: usize = 256;
const BYTES: usize = 256 * 1024;

#[derive(Default)]
pub struct Rows {
    pending: Vec<Value>,
    bytes: usize,
    pub count: usize,
}

impl Rows {
    // 除行数外还按输入字节估算大小，单个超宽行最多独占一批。
    pub async fn push(
        &mut self,
        row: Value,
        bytes: usize,
        sink: &mut Option<Sink<'_>>,
    ) -> Result<()> {
        self.pending.push(row);
        self.count += 1;
        self.bytes = self.bytes.saturating_add(bytes);
        if let Some(writer) = sink {
            if self.pending.len() >= ROWS || self.bytes >= BYTES {
                let mut frame = serde_json::to_vec(&self.pending)?;
                frame.push(b'\n');
                writer.write_all(&frame).await?;
                self.pending.clear();
                self.bytes = 0;
            }
        }
        Ok(())
    }

    pub fn finish(self, fields: Vec<String>, truncated: bool) -> QueryResult {
        QueryResult {
            rows: self.pending,
            fields: Some(fields),
            row_count: Some(self.count as u64),
            truncated,
        }
    }
}

// 只有收到中间帧时才创建暂存文件。Unix 创建后立即解除目录项，Windows 关闭句柄自动清除。
// 不保留可复用文件名，也不在错误中回显数据。小查询完全不经过文件系统。
fn anonymous_file() -> Result<File> {
    let mut opts = File::options();
    opts.create_new(true).read(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_ATTRIBUTE_TEMPORARY | FILE_FLAG_DELETE_ON_CLOSE
        opts.share_mode(0)
            .attributes(0x100)
            .custom_flags(0x04000000);
    }
    let path = std::env::temp_dir().join(format!("agent-db-{}", uuid::Uuid::new_v4()));
    let file = opts.open(&path)?;
    #[cfg(unix)]
    std::fs::remove_file(path)?;
    Ok(file)
}

pub struct Pending {
    buffer: Vec<u8>,
    file: Option<File>,
    count: u64,
}

impl Pending {
    pub fn new() -> Self {
        Self {
            buffer: b"{\n  \"rows\": [".to_vec(),
            file: None,
            count: 0,
        }
    }

    fn spill(&mut self) -> Result<()> {
        if self.file.is_none() && self.buffer.len() > 1024 * 1024 {
            self.file = Some(anonymous_file()?);
        }
        if let Some(file) = &mut self.file {
            if self.buffer.len() >= 64 * 1024 {
                file.write_all(&self.buffer)?;
                self.buffer.clear();
            }
        }
        Ok(())
    }

    // 按行缩进，沿用 serde_json 的转义和数值格式，避免拼接未转义的列名或值。
    fn pretty(&mut self, value: &Value, indent: &[u8]) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(value)?;
        for (i, line) in bytes.split(|&b| b == b'\n').enumerate() {
            if i != 0 {
                self.buffer.push(b'\n');
                self.buffer.extend_from_slice(indent);
            }
            self.buffer.extend_from_slice(line);
        }
        Ok(())
    }

    pub fn append(&mut self, rows: &[Value]) -> Result<()> {
        for row in rows {
            ensure!(row.is_object(), "daemon 行批次格式无效");
            if self.count > 0 {
                self.buffer.push(b',');
            }
            self.buffer.extend_from_slice(b"\n    ");
            self.pretty(row, b"    ")?;
            self.spill()?;
            self.count += 1;
        }
        Ok(())
    }

    pub fn publish(mut self, tail: Value, mut out: impl Write) -> Result<()> {
        let rows = tail
            .get("rows")
            .and_then(Value::as_array)
            .ok_or_else(|| anyhow::anyhow!("daemon 缺少最终行数据"))?;
        self.append(rows)?;
        ensure!(
            tail["rowCount"].as_u64() == Some(self.count),
            "daemon 分批行数不一致"
        );
        ensure!(tail["fields"].is_array(), "daemon 缺少列定义");
        self.buffer.extend_from_slice(b"\n  ],\n  \"fields\": ");
        self.pretty(&tail["fields"], b"  ")?;
        write!(self.buffer, ",\n  \"rowCount\": {}", self.count)?;
        if tail["truncated"] == true {
            self.buffer.extend_from_slice(b",\n  \"truncated\": true");
        }
        self.buffer.extend_from_slice(b"\n}\n");
        if let Some(mut file) = self.file {
            file.rewind()?;
            std::io::copy(&mut file, &mut out)?;
        }
        out.write_all(&self.buffer)?;
        out.flush()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn spill_output_matches_pretty_json_and_errors_are_atomic() {
        let mut pending = Pending::new();
        let row = json!({"x": "空格  \n \" \\ \t".repeat(128), "y": null});
        let rows = vec![row; 600];
        for batch in rows.chunks(51) {
            pending.append(batch).unwrap();
        }
        assert!(pending.file.is_some());
        let fields = vec!["x".to_owned(), "y".to_owned()];
        let expected = QueryResult {
            rows,
            fields: Some(fields.clone()),
            row_count: Some(600),
            truncated: true,
        };
        let mut output = Vec::new();
        pending
            .publish(
                json!({"fields":fields,"rows":[],"rowCount":600,"truncated":true}),
                &mut output,
            )
            .unwrap();
        assert_eq!(
            output,
            format!("{}\n", serde_json::to_string_pretty(&expected).unwrap()).as_bytes()
        );

        for invalid in [
            json!({}),
            json!({"rows":[],"fields":[],"rowCount":2}),
            json!({"rows":[1],"rowCount":2}),
        ] {
            let mut pending = Pending::new();
            pending.append(&[json!({"x":1})]).unwrap();
            let mut output = Vec::new();
            assert!(pending.publish(invalid, &mut output).is_err());
            assert!(output.is_empty());
        }
    }

    #[tokio::test]
    async fn batch_size_limits_preserve_all_rows_and_order() {
        for n in [0, 1, 255, 256, 257, 511, 512, 513] {
            for size in [1, BYTES / 2, BYTES + 1] {
                let mut wire = Vec::new();
                let mut rows = Rows::default();
                let expected: Vec<_> = (0..n).map(|i| json!({"x":i})).collect();
                for row in &expected {
                    rows.push(row.clone(), size, &mut Some(&mut wire as Sink<'_>))
                        .await
                        .unwrap();
                }
                let tail = rows.finish(vec!["x".to_owned()], false);
                let mut received = vec![];
                for frame in wire.split(|b| *b == b'\n').filter(|s| !s.is_empty()) {
                    let batch = serde_json::from_slice::<Vec<Value>>(frame).unwrap();
                    assert!(batch.len() <= ROWS);
                    received.extend(batch);
                }
                assert_eq!(tail.row_count, Some(n as u64));
                received.extend(tail.rows);
                assert_eq!(received, expected);
            }
        }
    }

    #[tokio::test]
    async fn blocked_reader_is_cancellable_and_disconnection_is_an_error() {
        let (mut tx, rx) = tokio::io::duplex(1);
        let mut rows = Rows::default();
        let mut sink = Some(&mut tx as Sink<'_>);
        let send = rows.push(json!({"x": 1}), BYTES, &mut sink);
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(20), send)
                .await
                .is_err()
        );
        drop(rx);
        assert!(rows.push(json!({"x":2}), BYTES, &mut sink).await.is_err());
    }
}
