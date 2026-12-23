//! `internal/mail/mail_test.go`（282 行）的直译 + MockServer / 解析 / 提取的补充用例。
//! 真实走 TCP：Dial → LOGIN → SELECT → FETCH(RFC822 字面量) → 解析 → 提取 → LOGOUT。

use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use whorl_mail::mail::{
    BUILTIN_LABELS, Config, ExtractOptions, MailError, Message, decode_header, dial, extract_code,
    html_to_text, parse_message, quick_code, snippet,
};
use whorl_mail::{MockServer, mock};

fn sample_inbox() -> Vec<Message> {
    let now = chrono::Utc::now();
    let fmt = |d: chrono::Duration| (now + d).format("%a, %d %b %Y %H:%M:%S +0000").to_string();
    vec![
        Message {
            seq: 1,
            subject: "欢迎注册 Example".into(),
            from: "no-reply@example.com".into(),
            date: fmt(chrono::Duration::minutes(-3)),
            body: "你好，这是一封欢迎邮件，没有验证码。".into(),
            ..Message::default()
        },
        Message {
            seq: 2,
            subject: "【Example】登录验证码".into(),
            from: "security@example.com".into(),
            date: fmt(chrono::Duration::minutes(-2)),
            body: "您的验证码是 481920，5 分钟内有效。如非本人操作请忽略。".into(),
            ..Message::default()
        },
        Message {
            seq: 3,
            subject: "【Example】重置密码".into(),
            from: "security@example.com".into(),
            date: fmt(chrono::Duration::minutes(-1)),
            body: "重置密码验证码：739184\n请勿泄露给他人。".into(),
            ..Message::default()
        },
    ]
}

async fn logged_in(cfg: Config) -> whorl_mail::Client {
    let mut c = dial(cfg, Duration::from_secs(5)).await.expect("Dial");
    c.login().await.expect("Login");
    c
}

/// TestMockServerRoundTrip 走完整链路：起 mock → LOGIN → SELECT → FETCH → 解析。
#[tokio::test]
async fn mock_server_round_trip() {
    let srv = MockServer::new("user@example.com", "s3cret", sample_inbox())
        .await
        .expect("起 mock");
    let mut c = dial(srv.config(), Duration::from_secs(5))
        .await
        .expect("Dial");
    c.login().await.expect("Login");
    let n = c.select().await.expect("Select");
    assert_eq!(n, 3, "EXISTS 应为 3");
    let msgs = c.fetch_recent(3).await.expect("FetchRecent");
    assert_eq!(msgs.len(), 3, "应拉到 3 封");
    // 中文主题要能原样读回（MIME 单词编码往返）
    assert_eq!(msgs[1].subject, "【Example】登录验证码");
    assert!(
        msgs[1].body.contains("481920"),
        "正文没带验证码: {:?}",
        msgs[1].body
    );
    assert_eq!(msgs[2].subject, "【Example】重置密码");
    assert!(msgs[2].body.contains("739184"));
    assert!(msgs[0].body.contains("欢迎邮件"));
    // 发件人 / 大小 / 摘要
    assert_eq!(msgs[1].from, "security@example.com");
    assert_eq!(msgs[1].to, "user@example.com", "mock 缺省 To 应回填");
    assert!(msgs[1].size > 0);
    assert!(
        msgs[1].date_unix > 0,
        "Date 应解析成毫秒: {:?}",
        msgs[1].date
    );
    assert!(msgs[1].date.ends_with("+00:00"), "{}", msgs[1].date);
    assert!(!msgs[1].snippet.is_empty());
    // 服务器侧确实收到 FETCH（不是客户端自己编的数据）
    assert_eq!(srv.fetched().await, vec![1, 2, 3]);
    c.logout().await;
    srv.close().await;
}

/// TestFetchRecentLimits 只拉最近 2 封时，序号应是 2:3。
#[tokio::test]
async fn fetch_recent_limits() {
    let srv = MockServer::new("u", "p", sample_inbox())
        .await
        .expect("起 mock");
    let mut c = logged_in(srv.config()).await;
    let msgs = c.fetch_recent(2).await.expect("FetchRecent");
    assert_eq!(msgs.len(), 2, "应拉到 2 封");
    assert_eq!((msgs[0].seq, msgs[1].seq), (2, 3), "应是第 2、3 封");
    assert_eq!(srv.fetched().await, vec![2, 3]);
    // n<=0 → 20 封（全部）
    let all = c.fetch_recent(0).await.expect("FetchRecent(0)");
    assert_eq!(all.len(), 3);
    let neg = c.fetch_recent(-5).await.expect("FetchRecent(-5)");
    assert_eq!(neg.len(), 3);
    c.logout().await;
    srv.close().await;
}

#[tokio::test]
async fn fetch_recent_empty_mailbox_returns_empty() {
    let srv = MockServer::new("u", "p", Vec::new())
        .await
        .expect("起 mock");
    let mut c = logged_in(srv.config()).await;
    assert_eq!(c.select().await.expect("select"), 0);
    assert_eq!(
        c.fetch_recent(5).await.expect("fetch"),
        Vec::<Message>::new()
    );
    assert!(srv.fetched().await.is_empty());
    c.logout().await;
    srv.close().await;
}

/// TestLoginRejected 密码错必须失败，不能静默"连上了"。
#[tokio::test]
async fn login_rejected() {
    let srv = MockServer::new("u", "right", sample_inbox())
        .await
        .expect("起 mock");
    let mut cfg = srv.config();
    cfg.password = "wrong".into();
    let mut c = dial(cfg, Duration::from_secs(5)).await.expect("Dial");
    let err = c.login().await.expect_err("密码错误时 Login 必须报错");
    assert!(matches!(err, MailError::CommandRejected(_)), "{err:?}");
    assert!(
        err.to_string().contains("NO [AUTHENTICATIONFAILED]"),
        "{err}"
    );
    // 未登录不能 SELECT
    let err = c.select().await.expect_err("未登录 SELECT 应失败");
    assert!(err.to_string().contains("先 LOGIN"), "{err}");
    c.close();
    srv.close().await;
}

#[tokio::test]
async fn login_quotes_special_characters() {
    let srv = MockServer::new("us\"er", "p\"a\\ss", sample_inbox())
        .await
        .expect("起 mock");
    let cfg = srv.config();
    let mut c = dial(cfg, Duration::from_secs(5)).await.expect("Dial");
    c.login()
        .await
        .expect("带引号/反斜杠/空格的凭据应按 IMAP 引号规则往返");
    assert_eq!(c.select().await.expect("select"), 3);
    c.logout().await;
    srv.close().await;
}

/// TestExtractCodePickNewest 提取应命中最新的那封（739184），不是旧的。
#[tokio::test]
async fn extract_code_pick_newest() {
    let srv = MockServer::new("u", "p", sample_inbox())
        .await
        .expect("起 mock");
    let mut c = logged_in(srv.config()).await;
    let msgs = c.fetch_recent(3).await.expect("FetchRecent");
    let got = extract_code(&msgs, &ExtractOptions::default()).expect("ExtractCode");
    assert_eq!(
        got.code, "739184",
        "应取最新一封（来自 seq={}）",
        got.message
    );
    assert_eq!(got.from_where, "body");
    assert_eq!(got.message, 3);
    assert_eq!(got.subject, "【Example】重置密码");
    assert_eq!(got.from, "security@example.com");
    assert_eq!(got.pattern, BUILTIN_LABELS[0]);
    assert!(
        got.matched.contains("739184"),
        "matched 应含命中片段: {:?}",
        got.matched
    );
    c.logout().await;
    srv.close().await;
}

/// TestExtractCodeSubjectFilter 主题过滤只扫登录那封（481920）。
#[tokio::test]
async fn extract_code_subject_filter() {
    let msgs = sample_inbox();
    let got = extract_code(
        &msgs,
        &ExtractOptions {
            subject: "登录".into(),
            ..Default::default()
        },
    )
    .expect("ExtractCode");
    assert_eq!(got.code, "481920", "应只命中登录邮件里的 481920");
    assert_eq!(got.message, 2);
    // 大小写不敏感子串
    let msgs = vec![Message {
        seq: 7,
        subject: "Your LOGIN Code".into(),
        body: "code: 555666".into(),
        ..Message::default()
    }];
    let got = extract_code(
        &msgs,
        &ExtractOptions {
            subject: "login".into(),
            ..Default::default()
        },
    )
    .expect("ci");
    assert_eq!(got.code, "555666");
    // 不匹配的主题 → 找不到
    let err = extract_code(
        &msgs,
        &ExtractOptions {
            subject: "reset".into(),
            ..Default::default()
        },
    )
    .unwrap_err();
    assert_eq!(err.to_string(), "没有找到验证码（扫了 0 封）");
}

/// TestExtractCodeCustomPattern 自定义正则。
#[tokio::test]
async fn extract_code_custom_pattern() {
    let msgs = vec![Message {
        seq: 1,
        subject: "x".into(),
        body: "your token: AB-1234-ZZ".into(),
        ..Message::default()
    }];
    let got = extract_code(
        &msgs,
        &ExtractOptions {
            pattern: r"AB-(\d{4})-ZZ".into(),
            ..Default::default()
        },
    )
    .expect("ExtractCode");
    assert_eq!(got.code, "1234");
    assert_eq!(got.pattern, "custom");
    // 非法正则 → 明确报错
    let err = extract_code(
        &msgs,
        &ExtractOptions {
            pattern: "(".into(),
            ..Default::default()
        },
    )
    .unwrap_err();
    assert!(matches!(err, MailError::BadRegex(_)), "{err:?}");
    assert!(err.to_string().starts_with("正则是非法的: "), "{err}");
}

/// TestExtractCodeNotFound 找不到时必须报错，不能返回空串当成功。
#[tokio::test]
async fn extract_code_not_found() {
    let msgs = vec![Message {
        seq: 1,
        subject: "hi".into(),
        body: "没有数字的一段话".into(),
        ..Message::default()
    }];
    let err = extract_code(
        &msgs,
        &ExtractOptions {
            pattern: r"\b(\d{6})\b".into(),
            ..Default::default()
        },
    )
    .unwrap_err();
    assert_eq!(err.to_string(), "没有找到验证码（扫了 1 封）");
    // 空列表
    let err = extract_code(&[], &ExtractOptions::default()).unwrap_err();
    assert_eq!(err.to_string(), "没有找到验证码（扫了 0 封）");
}

#[tokio::test]
async fn extract_code_limit_and_subject_source() {
    // 只有主题里带验证码 → from_where=subject
    let msgs = vec![Message {
        seq: 9,
        subject: "验证码 246810".into(),
        body: "请查收".into(),
        ..Message::default()
    }];
    let got = extract_code(&msgs, &ExtractOptions::default()).expect("subject hit");
    assert_eq!(got.code, "246810");
    assert_eq!(got.from_where, "subject");
    assert_eq!(got.matched, "验证码 246810");
    // Limit 只扫最新 N 封
    let mk = |seq: i64, code: &str| Message {
        seq,
        subject: "code".into(),
        body: format!("验证码 {code}"),
        ..Message::default()
    };
    let msgs = vec![mk(1, "111111"), mk(2, "222222"), mk(3, "333333")];
    let got = extract_code(
        &msgs,
        &ExtractOptions {
            limit: 1,
            ..Default::default()
        },
    )
    .expect("limit");
    assert_eq!(got.code, "333333");
    // 新版没有验证码、旧版有 → limit=1 只扫新版 → 找不到（不越过 Limit）
    let msgs = vec![
        mk(1, "111111"),
        Message {
            seq: 2,
            subject: "hi".into(),
            body: "无".into(),
            ..Message::default()
        },
    ];
    let err = extract_code(
        &msgs,
        &ExtractOptions {
            limit: 1,
            ..Default::default()
        },
    )
    .unwrap_err();
    assert_eq!(err.to_string(), "没有找到验证码（扫了 1 封）");
    // 字母数字内置模式（无数字开头 keyword）
    let msgs = vec![Message {
        seq: 1,
        subject: "x".into(),
        body: "verification code: AB12CD".into(),
        ..Message::default()
    }];
    let got = extract_code(&msgs, &ExtractOptions::default()).expect("alnum");
    assert_eq!(got.code, "AB12CD");
    assert_eq!(got.pattern, BUILTIN_LABELS[1]);
    // 裸 6 位数字
    let msgs = vec![Message {
        seq: 1,
        subject: "x".into(),
        body: "订单号 12345678 共 123456".into(),
        ..Message::default()
    }];
    let got = extract_code(&msgs, &ExtractOptions::default()).expect("digits");
    assert_eq!(got.code, "123456");
    assert_eq!(got.pattern, BUILTIN_LABELS[2]);
    // 裸 4-8 位数字（非 6 位且无 keyword 附近）
    let msgs = vec![Message {
        seq: 1,
        subject: "x".into(),
        body: "pin 4821 ok".into(),
        ..Message::default()
    }];
    let got = extract_code(&msgs, &ExtractOptions::default()).expect("4-8");
    assert_eq!(got.code, "4821");
    assert_eq!(got.pattern, BUILTIN_LABELS[3]);
    // 带 keyword 的 4-8 位优先
    let msgs = vec![Message {
        seq: 1,
        subject: "x".into(),
        body: "验证码：4821；订单 99887766".into(),
        ..Message::default()
    }];
    assert_eq!(
        extract_code(&msgs, &ExtractOptions::default())
            .expect("kw")
            .code,
        "4821"
    );
}

#[test]
fn quick_code_behaviour() {
    assert_eq!(quick_code("您的验证码是 481920，5 分钟内有效"), "481920");
    assert_eq!(quick_code("verification code 5522"), "5522");
    assert_eq!(
        quick_code("订单 99887766 完成"),
        "99887766",
        "reDigits6 找 4-8 位裸数字"
    );
    assert_eq!(quick_code("无数字"), "");
    assert_eq!(quick_code(""), "");
}

#[test]
fn builtin_patterns_are_original_go_regexes() {
    let p = whorl_mail::builtin_patterns();
    assert_eq!(p.len(), 4);
    assert!(
        p[0].starts_with("(?i)(?:验证码|校验码|动态码|verification\\s*code|your\\s*code|code)")
    );
    assert_eq!(
        BUILTIN_LABELS,
        [
            "builtin:验证码附近数字",
            "builtin:验证码附近字母数字",
            "builtin:6位数字",
            "builtin:4-8位数字"
        ]
    );
}

/// TestParseHTMLMultipart 多段邮件取 text/plain；只有 HTML 时去标签。
#[test]
fn parse_html_multipart() {
    let raw = [
        "From: a@b.c",
        &format!("Subject: =?UTF-8?B?{}?=", B64.encode("验证码".as_bytes())),
        "Date: Tue, 01 Dec 2026 10:00:00 +0800",
        "Content-Type: multipart/alternative; boundary=XYZ",
        "",
        "--XYZ",
        "Content-Type: text/plain; charset=UTF-8",
        "",
        "你的验证码是 654321",
        "--XYZ",
        "Content-Type: text/html; charset=UTF-8",
        "",
        "<p>你的验证码是 <b>999999</b></p>",
        "--XYZ--",
        "",
    ]
    .join("\r\n");
    let m = parse_message(1, raw.as_bytes());
    assert_eq!(m.subject, "验证码", "MIME 主题解码失败");
    assert!(
        m.body.contains("654321"),
        "应优先取 text/plain: {:?}",
        m.body
    );
    assert!(!m.body.contains("999999"), "有 plain 时不应混入 HTML 段");
    assert_eq!(m.from, "a@b.c");
    assert_eq!(m.date, "2026-12-01T10:00:00+08:00");
    assert_eq!(
        m.date_unix,
        chrono::DateTime::parse_from_rfc3339("2026-12-01T10:00:00+08:00")
            .expect("d")
            .timestamp_millis()
    );
    assert_eq!(m.size, raw.len() as i64);
    assert_eq!(m.snippet, "你的验证码是 654321");
    assert_eq!(m.to, "");
}

#[test]
fn parse_multipart_html_only_falls_back_to_stripped_html() {
    let raw = [
        "From: a@b.c",
        "Subject: hi",
        "Content-Type: multipart/alternative; boundary=\"b-1\"",
        "",
        "--b-1",
        "Content-Type: text/html; charset=UTF-8",
        "",
        "<p>验证码&nbsp;<b>998877</b></p>",
        "--b-1--",
    ]
    .join("\r\n");
    let m = parse_message(4, raw.as_bytes());
    assert!(m.body.contains("998877"), "{:?}", m.body);
    assert!(!m.body.contains('<'), "HTML 标签应去掉: {:?}", m.body);
    // 嵌套 multipart（mixed 包 alternative）
    let raw = [
        "Content-Type: multipart/mixed; boundary=outer",
        "",
        "--outer",
        "Content-Type: multipart/alternative; boundary=inner",
        "",
        "--inner",
        "Content-Type: text/plain",
        "",
        "inner text 123456",
        "--inner--",
        "--outer",
        "Content-Type: application/octet-stream",
        "",
        "binary",
        "--outer--",
    ]
    .join("\r\n");
    let m = parse_message(5, raw.as_bytes());
    assert_eq!(m.body, "inner text 123456");
    // multipart 缺 boundary → 空 body
    let raw = "Content-Type: multipart/mixed\r\n\r\nanything";
    let m = parse_message(6, raw.as_bytes());
    assert_eq!(m.body, "");
}

/// TestParseHTMLOnly HTML-only 邮件要能去标签拿到验证码。
#[test]
fn parse_html_only() {
    let raw = [
        "From: a@b.c",
        "Subject: code",
        "Content-Type: text/html; charset=UTF-8",
        "",
        "<html><body><script>var x=1;</script><p>验证码&nbsp;<b>112233</b></p></body></html>",
    ]
    .join("\r\n");
    let m = parse_message(2, raw.as_bytes());
    assert!(
        m.body.contains("112233"),
        "HTML 正文没取出验证码: {:?}",
        m.body
    );
    assert!(
        !m.body.contains("var x=1"),
        "script 内容应被丢弃: {:?}",
        m.body
    );
    assert!(!m.body.contains("<b>"), "{:?}", m.body);
    assert_eq!(m.body, "验证码 112233");
}

#[test]
fn html_to_text_rules() {
    assert_eq!(
        html_to_text("<style>p{}</style>hello<br>world<br/>!<br />x</p>y"),
        "hello\nworld\n!\nx\ny"
    );
    assert_eq!(
        html_to_text("a &amp; b &lt;c&gt; &quot;d&quot; &#39;e&#39;"),
        "a & b <c> \"d\" 'e'"
    );
    assert_eq!(html_to_text("a\n\n\n\nb"), "a\n\nb");
    assert_eq!(html_to_text("  \t x \r\n "), "x");
    assert_eq!(html_to_text("<SCRIPT type='x'>bad()</SCRIPT>ok"), "ok");
    assert_eq!(html_to_text(""), "");
}

#[test]
fn parse_transfer_encodings() {
    // base64 正文（含折行）
    let b64 = B64.encode("验证码 445566".as_bytes());
    let raw = format!(
        "Content-Type: text/plain; charset=UTF-8\r\nContent-Transfer-Encoding: base64\r\n\r\n{}\r\n{}\r\n",
        &b64[..4],
        &b64[4..]
    );
    let m = parse_message(1, raw.as_bytes());
    assert_eq!(m.body, "验证码 445566");
    // quoted-printable
    let raw = "Content-Type: text/plain\r\nContent-Transfer-Encoding: Quoted-Printable\r\n\r\n=E9=AA=8C=E8=AF=81=E7=A0=81 =\r\n778899=0Aok";
    let m = parse_message(1, raw.as_bytes());
    assert_eq!(m.body, "验证码 778899\nok");
    // 7bit 原样
    let raw = "Content-Type: text/plain\r\nContent-Transfer-Encoding: 7bit\r\n\r\nplain 1234";
    assert_eq!(parse_message(1, raw.as_bytes()).body, "plain 1234");
    // 非文本附件不读
    let raw = "Content-Type: image/png\r\nContent-Transfer-Encoding: base64\r\n\r\niVBORw0KGgo=";
    assert_eq!(parse_message(1, raw.as_bytes()).body, "");
    // 缺 Content-Type → 默认 text/plain
    let raw = "Subject: s\r\n\r\nbody 4 5 6";
    assert_eq!(parse_message(1, raw.as_bytes()).body, "body 4 5 6");
    // Content-Type 非法 → 回退 text/plain
    let raw = "Content-Type: garbage\r\n\r\nbody text";
    assert_eq!(parse_message(1, raw.as_bytes()).body, "body text");
}

#[test]
fn parse_headers_folding_encodings_and_fallbacks() {
    // 折行续行 + Q 编码 + 相邻编码字之间空白忽略
    let raw = concat!(
        "Subject: =?UTF-8?Q?=E9=AA=8C=E8=AF=81=E7=A0=81?=\r\n =?UTF-8?B?5o+Q6YaS?=\r\n",
        "From: \"Doe, John\" <john@example.com>\r\n",
        "To: a@b.c, =?UTF-8?B?5byg5LiJ?= <zs@example.com>\r\n",
        "Date: not a date\r\n",
        "X-Folded: line1\r\n\tline2\r\n",
        "\r\n",
        "hello"
    );
    let m = parse_message(3, raw.as_bytes());
    assert_eq!(m.subject, "验证码提醒");
    assert_eq!(m.from, "\"Doe, John\" <john@example.com>");
    assert_eq!(
        m.to,
        format!(
            "a@b.c, =?UTF-8?B?{}?= <zs@example.com>",
            B64.encode("张三".as_bytes())
        )
    );
    assert_eq!(m.date, "not a date", "解析失败的 Date 原样保留");
    assert_eq!(m.date_unix, 0);
    assert_eq!(m.body, "hello");
    assert_eq!(m.seq, 3);
    // 空 From → AddressList 失败/为空时回退原头
    let m = parse_message(1, b"From: \r\nSubject: x\r\n\r\nb");
    assert_eq!(m.from, "");
    // Date 合法 RFC1123（mock 用的格式）
    let m = parse_message(1, b"Date: Tue, 01 Dec 2026 10:00:00 +0800\r\n\r\nb");
    assert_eq!(m.date, "2026-12-01T10:00:00+08:00");
    assert_eq!(m.date_unix, 1796090400000);
}

#[test]
fn decode_header_variants() {
    assert_eq!(decode_header(""), "");
    assert_eq!(decode_header("plain ascii"), "plain ascii");
    assert_eq!(decode_header("=?UTF-8?B?5L2g5aW9?="), "你好");
    assert_eq!(
        decode_header("Re: =?utf-8?q?hello_world?= end"),
        "Re: hello world end"
    );
    assert_eq!(decode_header("=?ISO-8859-1?Q?a=20b?="), "a b");
    // 坏编码字保持原文
    assert_eq!(decode_header("=?UTF-8?B?!!!?="), "=?UTF-8?B?!!!?=");
    assert_eq!(decode_header("=?UTF-8?X?abc?="), "=?UTF-8?X?abc?=");
    assert_eq!(decode_header("prefix =?UTF-8?B?"), "prefix =?UTF-8?B?");
    assert_eq!(
        decode_header("=?UTF-8?B?5L2g?= mid =?UTF-8?B?5aW9?="),
        "你 mid 好",
        "非空白分隔的不合并、保留原间隔"
    );
    assert_eq!(decode_header("=?UTF-8?B?5L2g?=   =?UTF-8?B?5aW9?="), "你好");
}

#[test]
fn parse_message_unparseable_and_minimal() {
    // 空输入 → Go net/mail 解析失败 → 回退原文
    let m = parse_message(1, b"");
    assert_eq!(m.size, 0);
    assert_eq!(m.body, "");
    assert!(m.subject.starts_with("(解析失败: "), "{:?}", m.subject);
    // 没有空行：全部是头，body 为空
    let m = parse_message(2, b"Subject: only headers\r\n\r\n");
    assert_eq!(m.subject, "only headers");
    assert_eq!(m.body, "");
    // LF-only 换行
    let m = parse_message(3, b"Subject: lf\nFrom: x@y\n\nbody 7788\n");
    assert_eq!(m.subject, "lf");
    assert_eq!(m.from, "x@y");
    assert_eq!(m.body, "body 7788\n");
    // 解析失败时正文可继续跑正则
    let raw = b"Content-Type: text/plain\r\nSubject: fail\r\n";
    let m = parse_message(4, raw);
    assert_eq!(m.body, "Content-Type: text/plain\r\nSubject: fail\r\n");
    let got = extract_code(
        &[m],
        &ExtractOptions {
            pattern: r"fail".into(),
            ..Default::default()
        },
    );
    assert!(got.is_err(), "自定义正则无捕获组 → 不算命中");
}

#[test]
fn snippet_and_truncate() {
    assert_eq!(snippet("  a   b\tc\n\nd  ", 160), "a b c d");
    assert_eq!(snippet("一二三四五六", 3), "一二三…");
    assert_eq!(snippet("abc", 3), "abc");
    assert_eq!(snippet("", 10), "");
}

#[test]
fn config_addr_defaults_and_validate() {
    let mut c = Config {
        host: "imap.example.com".into(),
        username: " u ".into(),
        ..Config::default()
    };
    assert_eq!(c.addr(), "imap.example.com:143");
    assert_eq!(c.default_port(), 143);
    c.tls = true;
    assert_eq!(c.addr(), "imap.example.com:993");
    assert_eq!(c.default_port(), 993);
    c.validate().expect("validate");
    assert_eq!(c.port, 993, "port=0 → 默认端口");
    assert_eq!(c.mailbox, "INBOX");
    assert_eq!(c.username, "u", "Validate 应 trim");
    c.port = 1;
    assert_eq!(c.addr(), "imap.example.com:1");
    c.port = 70000;
    assert_eq!(c.validate().unwrap_err().to_string(), "port 越界: 70000");
    // IPv6 host 加方括号
    let c = Config {
        host: "::1".into(),
        port: 993,
        ..Config::default()
    };
    assert_eq!(c.addr(), "[::1]:993");
    let c = Config {
        host: "[::1]".into(),
        port: 993,
        ..Config::default()
    };
    assert_eq!(c.addr(), "[::1]:993");
    // 必填项
    let mut c = Config {
        host: "  ".into(),
        username: "u".into(),
        ..Config::default()
    };
    assert_eq!(c.validate().unwrap_err().to_string(), "host 必填");
    let mut c = Config {
        host: "h".into(),
        ..Config::default()
    };
    assert_eq!(c.validate().unwrap_err().to_string(), "username 必填");
    // 已有 mailbox 不覆盖
    let mut c = Config {
        host: "h".into(),
        username: "u".into(),
        mailbox: "Sent".into(),
        ..Config::default()
    };
    c.validate().expect("ok");
    assert_eq!(c.mailbox, "Sent");
}

#[test]
fn message_and_extraction_json_shape() {
    let m = Message {
        seq: 2,
        subject: "s".into(),
        from: "f".into(),
        to: "t".into(),
        date: "d".into(),
        date_unix: 5,
        body: "b".into(),
        snippet: "sn".into(),
        size: 9,
    };
    let v = serde_json::to_value(&m).expect("ser");
    for k in [
        "seq", "subject", "from", "to", "date", "dateUnix", "body", "snippet", "size",
    ] {
        assert!(v.get(k).is_some(), "Message 缺少键 {k}");
    }
    let back: Message = serde_json::from_value(v).expect("de");
    assert_eq!(back, m);
    let e = whorl_mail::Extraction {
        code: "1".into(),
        pattern: "p".into(),
        message: 2,
        subject: "s".into(),
        from: "f".into(),
        matched: "m".into(),
        from_where: "body".into(),
    };
    let v = serde_json::to_value(&e).expect("ser");
    for k in [
        "code",
        "pattern",
        "message",
        "subject",
        "from",
        "matched",
        "fromWhere",
    ] {
        assert!(v.get(k).is_some(), "Extraction 缺少键 {k}");
    }
    let back: whorl_mail::Extraction = serde_json::from_value(v).expect("de");
    assert_eq!(back, e);
    let c = Config {
        host: "h".into(),
        username: "u".into(),
        tls: true,
        insecure: true,
        ..Config::default()
    };
    let v = serde_json::to_value(&c).expect("ser");
    for k in [
        "host", "port", "username", "password", "tls", "insecure", "mailbox",
    ] {
        assert!(v.get(k).is_some(), "Config 缺少键 {k}");
    }
}

/// TestMockUnsupportedCommand 不支持的动令回 BAD（不是假装成功）。
#[tokio::test]
async fn mock_unsupported_command() {
    let srv = MockServer::new("u", "p", sample_inbox())
        .await
        .expect("起 mock");
    let mut c = logged_in(srv.config()).await;
    for cmd in [
        "IDLE",
        "SEARCH ALL",
        "UID FETCH 1:* (RFC822)",
        "STORE 1 +FLAGS (\\Seen)",
        "LIST \"\" \"*\"",
        "FROBNICATE",
    ] {
        let err = c.send_raw(cmd).await.expect_err(&format!("{cmd} 应被拒绝"));
        assert!(err.to_string().contains("BAD"), "{cmd}: {err}");
    }
    let err = c.send_raw("IDLE").await.unwrap_err();
    assert!(err.to_string().contains("WhorlMock 不支持 IDLE"), "{err}");
    // CAPABILITY / NOOP 正常
    assert!(c.capability().await.expect("capability")[0].contains("CAPABILITY IMAP4rev1"));
    assert!(c.send_raw("NOOP").await.expect("noop").is_empty());
    c.logout().await;
    srv.close().await;
}

#[tokio::test]
async fn mock_select_other_mailbox_and_fetch_before_select() {
    let srv = MockServer::new("u", "p", sample_inbox())
        .await
        .expect("起 mock");
    let mut cfg = srv.config();
    cfg.mailbox = "Archive".into();
    let mut c = logged_in(cfg).await;
    let err = c.select().await.unwrap_err();
    assert!(
        err.to_string().contains("NO 没有这个邮箱: Archive"),
        "{err}"
    );
    c.logout().await;
    srv.close().await;
}

/// TestHTTPServerIsNotIMAP 连一个普通 HTTP 服务器必须明确失败（不是卡死）。
#[tokio::test]
async fn http_server_is_not_imap() {
    let ln = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let port = i64::from(ln.local_addr().expect("addr").port());
    let server = tokio::spawn(async move {
        while let Ok((mut s, _)) = ln.accept().await {
            let _ = s
                .write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n")
                .await;
        }
    });
    let mut cfg = Config {
        host: "127.0.0.1".into(),
        port,
        ..Config::default()
    };
    cfg.mailbox = "INBOX".into();
    let err = dial(cfg, Duration::from_secs(2))
        .await
        .err()
        .expect("对 HTTP 服务器 Dial 应失败");
    assert!(matches!(err, MailError::NotImap(_)), "{err:?}");
    assert_eq!(
        err.to_string(),
        r#"不是 IMAP 服务器（greeting: "HTTP/1.1 400 Bad Request"）"#
    );
    server.abort();
}

#[tokio::test]
async fn dial_failure_and_silent_server() {
    // 连接被拒
    let ln = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let port = i64::from(ln.local_addr().expect("addr").port());
    drop(ln);
    let cfg = Config {
        host: "127.0.0.1".into(),
        port,
        ..Config::default()
    };
    let err = dial(cfg, Duration::from_secs(2))
        .await
        .err()
        .expect("拒连应失败");
    assert!(
        err.to_string().starts_with("连不上 IMAP 127.0.0.1:"),
        "{err}"
    );
    // 连上但不发 greeting → 超时（不是挂死）
    let ln = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let port = i64::from(ln.local_addr().expect("addr").port());
    let hold = tokio::spawn(async move {
        let mut keep = Vec::new();
        while let Ok((s, _)) = ln.accept().await {
            keep.push(s);
        }
    });
    let cfg = Config {
        host: "127.0.0.1".into(),
        port,
        ..Config::default()
    };
    let t0 = std::time::Instant::now();
    let err = dial(cfg, Duration::from_millis(300))
        .await
        .err()
        .expect("静默服务器应超时");
    assert!(
        t0.elapsed() < Duration::from_secs(3),
        "应按 timeout 返回而不是挂死"
    );
    assert!(err.to_string().starts_with("读 greeting 失败: "), "{err}");
    hold.abort();
}

#[tokio::test]
async fn default_timeout_is_used_for_zero() {
    let srv = MockServer::new("u", "p", sample_inbox())
        .await
        .expect("mock");
    let mut c = dial(srv.config(), Duration::ZERO)
        .await
        .expect("timeout=0 → 15s");
    c.login().await.expect("login");
    assert_eq!(c.config().username, "u");
    c.logout().await;
    // Logout 之后连接已关：再发命令报 Closed
    let err = c.select().await.unwrap_err();
    assert!(matches!(err, MailError::Closed), "{err:?}");
    // 重复 logout 无害
    c.logout().await;
    c.close();
    srv.close().await;
}

#[tokio::test]
async fn mock_on_port_fixed_and_parse_range() {
    // 找一个空闲端口再交给 on_port 固定绑定
    let probe = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let port = i64::from(probe.local_addr().expect("addr").port());
    drop(probe);
    let srv = MockServer::on_port("127.0.0.1", port, "u", "p", sample_inbox())
        .await
        .expect("on_port");
    assert_eq!(srv.port(), port);
    let cfg = srv.config();
    assert_eq!(cfg.port, port);
    let mut c = logged_in(cfg).await;
    assert_eq!(
        c.fetch_recent(1)
            .await
            .expect("fetch")
            .last()
            .expect("one")
            .seq,
        3
    );
    c.logout().await;
    srv.close().await;
    // port<=0 → 随机端口
    let srv = MockServer::on_port("127.0.0.1", 0, "u", "p", Vec::new())
        .await
        .expect("random");
    assert!(srv.port() > 0);
    srv.close().await;

    assert_eq!(mock::parse_range("1:3", 10).expect("range"), (1, 3));
    assert_eq!(mock::parse_range("5", 10).expect("single"), (5, 5));
    assert_eq!(mock::parse_range("2:*", 10).expect("star"), (2, 10));
    assert_eq!(mock::parse_range("*:2", 10).expect("rev"), (2, 10));
    assert_eq!(mock::parse_range("8:3", 10).expect("swapped"), (3, 8));
    assert!(mock::parse_range("", 10).is_err());
    assert!(mock::parse_range("a:b", 10).is_err());
    assert!(mock::parse_range("1:x", 10).is_err());
    assert_eq!(mock::unquote_imap(" \"a\\\"b\\\\c\" "), "a\"b\\c");
    assert_eq!(mock::unquote_imap("INBOX"), "INBOX");
}

#[tokio::test]
async fn mock_fetch_out_of_range_and_bad_range_rejected() {
    let srv = MockServer::new("u", "p", sample_inbox())
        .await
        .expect("mock");
    let mut c = logged_in(srv.config()).await;
    c.select().await.expect("select");
    // 客户端直接发 FETCH 11:20（越过 EXISTS）→ mock 回 OK 但不产出任何字面量
    let lines = c.send_raw("FETCH 11:20 (RFC822)").await.expect("empty ok");
    assert!(lines.is_empty(), "{lines:?}");
    let err = c.send_raw("FETCH x (RFC822)").await.unwrap_err();
    assert!(err.to_string().contains("序号范围非法: x"), "{err}");
    let err = c.send_raw("FETCH").await.unwrap_err();
    assert!(err.to_string().contains("需要序号范围"), "{err}");
    c.logout().await;
    srv.close().await;
}

#[tokio::test]
async fn mock_renders_rfc822_fallback_headers() {
    let raw = mock::render_rfc822(&Message {
        seq: 1,
        body: "验证码 123456".into(),
        ..Message::default()
    });
    let s = String::from_utf8(raw.clone()).expect("utf8");
    assert!(s.contains("From: noreply@example.com\r\n"));
    assert!(s.contains("To: user@example.com\r\n"));
    assert!(
        s.contains(&format!(
            "Subject: =?UTF-8?B?{}?=\r\n",
            B64.encode("(无主题)".as_bytes())
        )),
        "非 ASCII 主题应按 MIME 单词编码: {s:?}"
    );
    assert!(s.contains("Date: ") && s.contains(" +0000\r\n"));
    assert!(s.contains("Message-ID: <mock-1-"));
    assert!(s.contains("Content-Transfer-Encoding: base64\r\n"));
    let m = parse_message(1, &raw);
    assert_eq!(m.subject, "(无主题)");
    assert_eq!(m.body, "验证码 123456");
    assert!(m.date_unix > 0, "缺省 Date 应是合法 RFC1123Z: {}", m.date);
    // 纯 ASCII 主题不编码
    let raw = mock::render_rfc822(&Message {
        seq: 2,
        subject: "Hello".into(),
        from: "A <a@b.c>".into(),
        to: "d@e.f".into(),
        date: "Mon, 01 Dec 2026 10:00:00 +0800".into(),
        body: "x".into(),
        ..Message::default()
    });
    let s = String::from_utf8(raw).expect("utf8");
    assert!(s.contains("Subject: Hello\r\n"));
    assert!(s.contains("From: A <a@b.c>\r\n"));
}

/// 读取直到累积字节包含 `\r\n` 或对端关闭；TCP 单次 read 可能只拿到分段内容。
async fn read_until_crlf(s: &mut tokio::net::TcpStream, buf: &mut Vec<u8>) -> String {
    let res = tokio::time::timeout(Duration::from_secs(5), async {
        let mut chunk = [0u8; 256];
        while !buf.windows(2).any(|w| w == b"\r\n") {
            let n = s.read(&mut chunk).await.expect("read");
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
        }
    })
    .await;
    if res.is_err() {
        panic!(
            "read_until_crlf 超时，已累积内容: {:?}",
            String::from_utf8_lossy(buf)
        );
    }
    let end = buf
        .windows(2)
        .position(|w| w == b"\r\n")
        .map_or(buf.len(), |i| i + 2);
    let line: Vec<u8> = buf.drain(..end).collect();
    String::from_utf8_lossy(&line).into_owned()
}

#[tokio::test]
async fn mock_greeting_then_close_is_clean_eof() {
    // 连上就断：handler 读到 EOF 正常退出，不 panic
    let srv = MockServer::new("u", "p", sample_inbox())
        .await
        .expect("mock");
    let mut s = tokio::net::TcpStream::connect(("127.0.0.1", srv.port() as u16))
        .await
        .expect("connect");
    let mut buf = Vec::new();
    let g = read_until_crlf(&mut s, &mut buf).await;
    assert_eq!(g, "* OK [CAPABILITY IMAP4rev1] WhorlMock IMAP ready\r\n");
    s.write_all(b"BADLINE\r\n").await.expect("write");
    let bad = read_until_crlf(&mut s, &mut buf).await;
    assert_eq!(bad, "* BAD 命令格式不对\r\n");
    drop(s);
    srv.close().await;
    // 这里 srv 关闭后端口应很快拒绝连接
    let mut ok = false;
    for _ in 0..20 {
        if tokio::net::TcpStream::connect(("127.0.0.1", srv.port() as u16))
            .await
            .is_err()
        {
            ok = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(ok, "MockServer::close 后端口应拒绝连接");
}
