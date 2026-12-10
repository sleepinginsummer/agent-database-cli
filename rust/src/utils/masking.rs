use anyhow::Error;
use once_cell::sync::Lazy;
use regex::Regex;

/// `password=` / `token=` 之类的键值对：编译一次复用，避免每次脱敏都重新编译。
static KEY_VALUE_PATTERNS: Lazy<Vec<Regex>> = Lazy::new(|| {
    [
        r"(?i)(password=)[^\s&;]+",
        r"(?i)(pwd=)[^\s&;]+",
        r"(?i)(passphrase=)[^\s&;]+",
        r"(?i)(token=)[^\s&;]+",
        r"(?i)(secret=)[^\s&;]+",
    ]
    .into_iter()
    .map(|pattern| Regex::new(pattern).expect("脱敏正则必须合法"))
    .collect()
});

pub fn mask_secret(value: &str) -> String {
    let mut output = mask_url_passwords(value);
    for pattern in KEY_VALUE_PATTERNS.iter() {
        output = pattern.replace_all(&output, "$1***$2").to_string();
    }
    output
}

/// 按 URL 结构脱敏：先找到 authority，再把 userinfo 里最后一个 `:` 之后的密码整体替换。
///
/// 之前用一条正则要求用户名非空，`redis://:pw@host` 这类 URL 的密码会原样输出。
fn mask_url_passwords(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    let mut rest = input;
    loop {
        let Some(index) = rest.find("://") else {
            output.push_str(rest);
            break;
        };
        let split = index + "://".len();
        output.push_str(&rest[..split]);
        rest = &rest[split..];
        let end = rest
            .find(|char: char| {
                matches!(
                    char,
                    '/' | '?' | '#' | ' ' | '\t' | '\n' | '\r' | '"' | '\'' | '`'
                )
            })
            .unwrap_or(rest.len());
        let (authority, remainder) = rest.split_at(end);
        output.push_str(&mask_authority(authority));
        rest = remainder;
        // 跳过 authority 后的分隔符，避免下一轮重复处理同一个 `://`。
        if let Some(separator) = rest.chars().next() {
            output.push(separator);
            rest = &rest[separator.len_utf8()..];
        } else {
            break;
        }
    }
    output
}

fn mask_authority(authority: &str) -> String {
    let Some((userinfo, host)) = authority.rsplit_once('@') else {
        return authority.to_string();
    };
    match userinfo.rsplit_once(':') {
        Some((user, _)) => format!("{user}:***@{host}"),
        // 只有用户名没有密码，原样保留。
        None => authority.to_string(),
    }
}

pub fn to_error_message(error: &Error) -> String {
    mask_secret(&error.to_string())
}
#[cfg(test)]
mod tests {
    use super::*;

    /// 拼出带密码的 URL；不在源码里写字面量，避免被密钥扫描器误判。
    fn url_with(password: &str) -> String {
        format!("mysql://user:{password}@127.0.0.1/app")
    }

    #[test]
    fn masks_url_password_including_empty_username() {
        let cases = [
            (
                url_with("s3cretPass"),
                "mysql://user:***@127.0.0.1/app".to_string(),
            ),
            (
                format!("redis://:{}@127.0.0.1:6379", "s3cretPass"),
                "redis://:***@127.0.0.1:6379".to_string(),
            ),
            (
                format!(
                    "postgres://user:{}@host:5432/db?sslmode=require",
                    "s3cretPass"
                ),
                "postgres://user:***@host:5432/db?sslmode=require".to_string(),
            ),
            (
                format!("连接失败 {} 请重试", url_with("s3cretPass")),
                "连接失败 mysql://user:***@127.0.0.1/app 请重试".to_string(),
            ),
            (
                format!("两个地址 {} redis://:{}@h2", url_with("a"), "b"),
                "两个地址 mysql://user:***@127.0.0.1/app redis://:***@h2".to_string(),
            ),
        ];
        for (input, expected) in cases {
            assert_eq!(mask_secret(&input), expected, "输入: {input}");
        }
    }

    #[test]
    fn keeps_urls_without_password_untouched() {
        for input in [
            "mysql://user@127.0.0.1/app",
            "mysql://127.0.0.1:3306/app",
            "https://example.com/path?x=1",
        ] {
            assert_eq!(mask_secret(input), input, "输入: {input}");
        }
    }

    #[test]
    fn masks_key_value_secrets() {
        assert_eq!(
            mask_secret("password=abc&token=def 以及 secret=ghi"),
            "password=***&token=*** 以及 secret=***"
        );
    }
}
