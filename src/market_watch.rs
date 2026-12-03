//! Read-only public-market watchlist. No requests run until the page is visible.
//! Tencent's quote/minute endpoints were identified from Wisland's MIT source;
//! this module independently parses their JSON and never creates sample prices.
use eframe::egui;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    io::Read,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    time::{Duration, Instant},
};

pub(crate) const HEIGHT: f32 = 360.0;
const REFRESH: Duration = Duration::from_secs(60);
const MAX_SYMBOLS: usize = 12;
const MAX_BODY: usize = 1024 * 1024;
const MAX_POINTS: usize = 1500;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Config {
    symbols: Vec<String>,
    selected: String,
    auto_refresh: bool,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            symbols: vec!["sh000001".into(), "sz399001".into(), "usAAPL".into()],
            selected: "sh000001".into(),
            auto_refresh: true,
        }
    }
}
impl Config {
    fn normalize(&mut self) {
        let mut symbols = Vec::new();
        for raw in &self.symbols {
            if let Ok(code) = normalize_symbol(raw) {
                if !symbols.contains(&code) && symbols.len() < MAX_SYMBOLS {
                    symbols.push(code);
                }
            }
        }
        self.symbols = symbols;
        if !self.symbols.contains(&self.selected) {
            self.selected = self.symbols.first().cloned().unwrap_or_default();
        }
    }
}

pub(crate) fn normalize_symbol(raw: &str) -> Result<String, String> {
    let raw = raw.trim();
    if raw.len() < 1 || raw.len() > 24 || !raw.is_ascii() {
        return Err(crate::tr!("请输入 sh600519、sz000001 或 AAPL 一类代码", "Enter a code such as sh600519, sz000001 or AAPL").into());
    }
    let lower = raw.to_ascii_lowercase();
    if (lower.starts_with("sh") || lower.starts_with("sz"))
        && lower[2..].bytes().all(|b| b.is_ascii_digit())
    {
        let (prefix, number) = lower.split_at(2);
        if number.len() == 6 && number.bytes().all(|b| b.is_ascii_digit()) {
            return Ok(format!("{prefix}{number}"));
        }
        return Err(crate::tr!("沪深代码须含 sh/sz 和六位数字，例如 sh600519", "China stock codes need sh/sz and six digits, such as sh600519").into());
    }
    let ticker = if raw.starts_with("us") && raw[2..].bytes().any(|b| b.is_ascii_uppercase()) {
        &raw[2..]
    } else if raw.starts_with("US:") {
        &raw[3..]
    } else {
        raw
    };
    let upper = ticker.to_ascii_uppercase();
    let ticker = upper
        .strip_suffix(".OQ")
        .or_else(|| upper.strip_suffix(".N"))
        .unwrap_or(&upper);
    if ticker.is_empty()
        || ticker.len() > 16
        || !ticker.as_bytes()[0].is_ascii_alphabetic()
        || !ticker
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || matches!(b, b'.' | b'-'))
        || ticker.ends_with(['.', '-'])
        || ticker.contains("..")
    {
        return Err(crate::tr!("美股请输入字母代码，例如 AAPL；沪深股票需带 sh/sz 前缀", "Use a US ticker such as AAPL; China stock codes need sh/sz").into());
    }
    Ok(format!("us{ticker}"))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Point {
    pub minute: u16,
    pub price: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Quote {
    pub code: String,
    pub name: String,
    pub price: f64,
    pub change: f64,
    pub percent: f64,
    pub previous: f64,
    pub currency: String,
    pub source_time: String,
    pub source_utc: Option<i64>,
    pub day: String,
    pub market_status: String,
    pub delayed: bool,
    pub points: Vec<Point>,
    pub fetched_at: i64,
}
impl Quote {
    fn valid(&self) -> bool {
        let currency = if self.code.starts_with("us") {
            "USD"
        } else {
            "CNY"
        };
        normalize_symbol(&self.code).as_deref() == Ok(self.code.as_str())
            && !self.name.is_empty()
            && self.name.chars().count() <= 100
            && !self.name.chars().any(char::is_control)
            && self.price.is_finite()
            && self.price > 0.0
            && self.previous.is_finite()
            && self.previous > 0.0
            && self.change.is_finite()
            && self.percent.is_finite()
            && self.points.len() <= MAX_POINTS
            && self
                .points
                .iter()
                .all(|p| p.price.is_finite() && p.price > 0.0 && p.minute < 1440)
            && self
                .points
                .windows(2)
                .all(|pair| pair[0].minute < pair[1].minute)
            && self.source_time.len() <= 32
            && self.source_utc.is_some()
            && self.source_utc == quote_utc(&self.code, &self.source_time)
            && self.currency == currency
            && self.day.len() <= 10
            && self.market_status.len() <= 100
    }
    pub(crate) fn freshness(&self, now: i64) -> &'static str {
        if now < self.fetched_at.saturating_sub(60) || now.saturating_sub(self.fetched_at) > 180 {
            crate::tr!("缓存", "Cached")
        } else if self.market_status.contains("交易中")
            && self
                .source_utc
                .is_some_and(|at| now.saturating_sub(at) > 15 * 60)
        {
            crate::tr!("行情时间较早", "Older quote")
        } else if self.delayed {
            crate::tr!("延时行情", "Delayed quote")
        } else {
            crate::tr!("最近获取", "Just fetched")
        }
    }

    pub(crate) fn market_status_label(&self) -> &str {
        match self.market_status.as_str() {
            "交易中" => crate::tr!("交易中", "Trading"),
            "交易状态未提供" => crate::tr!("交易状态未提供", "Status unavailable"),
            status => status,
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    config: Config,
    quotes: BTreeMap<String, Quote>,
}
fn data_path() -> PathBuf {
    crate::model::config_dir().join("market-watch.json")
}
fn load() -> Saved {
    let Ok(file) = std::fs::File::open(data_path()) else {
        return Saved::default();
    };
    let Ok(mut saved) = serde_json::from_reader::<_, Saved>(file.take(2 * MAX_BODY as u64)) else {
        return Saved::default();
    };
    saved.config.normalize();
    saved
        .quotes
        .retain(|code, q| saved.config.symbols.contains(code) && code == &q.code && q.valid());
    saved
}

struct Batch {
    epoch: u64,
    results: Vec<(String, Result<Quote, String>)>,
}
struct Job {
    cancel: Arc<AtomicBool>,
    receiver: mpsc::Receiver<Batch>,
}
impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

pub(crate) struct State {
    config: Config,
    pub(crate) quotes: BTreeMap<String, Quote>,
    pub(crate) errors: BTreeMap<String, String>,
    pub(crate) input: String,
    pub(crate) message: String,
    save_error: Option<String>,
    job: Option<Job>,
    epoch: u64,
    visible: bool,
    last_attempt: Option<Instant>,
}
impl Default for State {
    fn default() -> Self {
        let saved = load();
        Self::new(saved.config, saved.quotes)
    }
}
impl State {
    fn new(mut config: Config, quotes: BTreeMap<String, Quote>) -> Self {
        config.normalize();
        Self {
            config,
            quotes,
            errors: BTreeMap::new(),
            input: String::new(),
            message: String::new(),
            save_error: None,
            job: None,
            epoch: 0,
            visible: false,
            last_attempt: None,
        }
    }
    pub(crate) fn selected(&self) -> &str {
        &self.config.selected
    }
    pub(crate) fn symbols(&self) -> &[String] {
        &self.config.symbols
    }
    pub(crate) fn automatic(&self) -> bool {
        self.config.auto_refresh
    }
    pub(crate) fn busy(&self) -> bool {
        self.job.is_some()
    }
    pub(crate) fn cooldown(&self) -> u64 {
        self.last_attempt.map_or(0, |at| {
            REFRESH.saturating_sub(at.elapsed()).as_secs() + u64::from(at.elapsed() < REFRESH)
        })
    }
    fn save(&mut self) {
        self.save_to(&data_path());
    }
    fn save_to(&mut self, path: &Path) {
        let result = (|| {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|_| crate::tr!("无法创建行情设置目录", "Could not create the quote settings folder"))?;
            }
            let bytes = serde_json::to_vec_pretty(&Saved {
                config: self.config.clone(),
                quotes: self.quotes.clone(),
            })
            .map_err(|_| crate::tr!("无法保存行情设置", "Could not save quote settings"))?;
            // Config and the last real observations are one snapshot. A failed
            // write is reported and never replaces the visible data with zeroes.
            crate::model::atomic_write(path, &bytes)
                .map_err(|_| crate::tr!("行情设置未能写入磁盘，保留原有设置", "Quote settings could not be saved; previous settings kept"))
        })();
        self.save_error = result.err().map(|error: &str| error.to_owned());
    }
    pub(crate) fn status(&self) -> (String, bool) {
        let market_error = self.errors.get(self.selected());
        if let Some(error) = &self.save_error {
            (
                market_error.map_or_else(
                    || error.clone(),
                    |market| crate::tr!("{error}；行情：{market}", "{error}; quotes: {market}";),
                ),
                true,
            )
        } else if let Some(error) = market_error {
            (error.clone(), true)
        } else {
            (self.message.clone(), false)
        }
    }
    fn invalidate(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        if let Some(job) = &self.job {
            job.cancel.store(true, Ordering::Release);
        }
    }
    pub(crate) fn select(&mut self, code: &str) {
        if self.config.symbols.iter().any(|s| s == code) {
            self.config.selected = code.into();
            self.save();
        }
    }
    pub(crate) fn add(&mut self) {
        let result = normalize_symbol(&self.input);
        match result {
            Err(error) => self.message = error,
            Ok(code) => {
                if !self.config.symbols.contains(&code) && self.config.symbols.len() >= MAX_SYMBOLS
                {
                    self.message = crate::tr!("最多保存 {MAX_SYMBOLS} 个自选代码", "Save up to {MAX_SYMBOLS} symbols";);
                    return;
                }
                if !self.config.symbols.contains(&code) {
                    self.config.symbols.push(code.clone());
                    self.invalidate();
                }
                self.config.selected = code;
                self.input.clear();
                self.message = crate::tr!("代码已加入；行情由源站验证，点击刷新获取", "Symbol added; refresh to verify and fetch quotes").into();
                self.save();
            }
        }
    }
    pub(crate) fn remove_selected(&mut self) {
        let code = self.config.selected.clone();
        self.config.symbols.retain(|s| s != &code);
        self.quotes.remove(&code);
        self.errors.remove(&code);
        self.config.normalize();
        self.invalidate();
        self.message = crate::tr!("已移除自选代码", "Symbol removed").into();
        self.save();
    }
    pub(crate) fn toggle_automatic(&mut self) {
        self.config.auto_refresh = !self.config.auto_refresh;
        if !self.config.auto_refresh {
            self.invalidate();
        }
        self.save();
    }
    pub(crate) fn refresh(&mut self, ctx: &egui::Context) {
        if !self.visible || self.job.is_some() || self.cooldown() > 0 {
            return;
        }
        if self.config.symbols.is_empty() {
            self.message = crate::tr!("先添加一个自选代码", "Add a symbol first").into();
            return;
        }
        let codes = self.config.symbols.clone();
        let epoch = self.epoch;
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let repaint = ctx.clone();
        let (sender, receiver) = mpsc::channel();
        match std::thread::Builder::new()
            .name("market-watch".into())
            .spawn(move || {
                let results = fetch_batch(&codes, &flag);
                let _ = sender.send(Batch { epoch, results });
                repaint.request_repaint();
            }) {
            Ok(_) => {
                self.last_attempt = Some(Instant::now());
                self.job = Some(Job { cancel, receiver });
                self.message = crate::tr!("正在获取公开行情…", "Fetching public quotes…").into();
            }
            Err(_) => self.message = crate::tr!("无法启动行情读取，请稍后重试", "Could not start fetching quotes; try again shortly").into(),
        }
    }
    fn apply(&mut self, batch: Batch) {
        if !self.visible || batch.epoch != self.epoch {
            return;
        }
        let mut failures = 0;
        for (code, result) in batch.results {
            if !self.config.symbols.contains(&code) {
                continue;
            }
            match result {
                Ok(quote) => {
                    self.quotes.insert(code.clone(), quote);
                    self.errors.remove(&code);
                }
                Err(error) => {
                    failures += 1;
                    self.errors.insert(code, error);
                }
            }
        }
        self.message = if failures == 0 {
            crate::tr!("行情已获取；请以源站时间为准", "Quotes fetched; check the source time").into()
        } else {
            crate::tr!("{failures} 个代码读取失败，保留最近真实数据", "{failures} symbols failed; last real quotes kept";)
        };
        self.save();
    }
    pub(crate) fn poll(&mut self, ctx: &egui::Context, visible: bool) {
        if self.visible && !visible {
            self.invalidate();
        }
        self.visible = visible;
        let result = self
            .job
            .as_ref()
            .and_then(|job| match job.receiver.try_recv() {
                Ok(batch) => Some(Ok(batch)),
                Err(mpsc::TryRecvError::Disconnected) => Some(Err(())),
                Err(mpsc::TryRecvError::Empty) => None,
            });
        if let Some(result) = result {
            self.job = None;
            match result {
                Ok(batch) => self.apply(batch),
                Err(()) if visible => self.message = crate::tr!("行情读取意外结束；可稍后重试", "Quote fetch ended unexpectedly; try again shortly").into(),
                _ => {}
            }
        }
        if visible && self.config.auto_refresh && self.job.is_none() && self.cooldown() == 0 {
            self.refresh(ctx);
        }
        if visible {
            ctx.request_repaint_after(if self.job.is_some() {
                Duration::from_millis(200)
            } else {
                Duration::from_secs(1)
            });
        }
    }
    pub(crate) fn source_label(&self) -> &'static str {
        crate::tr!("腾讯公开行情 · 可能延时", "Tencent public quotes · May be delayed")
    }
}

fn finite(s: &Value) -> Option<f64> {
    s.as_str()?.parse::<f64>().ok().filter(|n| n.is_finite())
}
fn field<'a>(fields: &'a [Value], index: usize) -> Result<&'a str, String> {
    fields
        .get(index)
        .and_then(Value::as_str)
        .ok_or_else(|| crate::tr!("行情字段缺失", "Quote fields are missing").into())
}
fn market_prefix(code: &str) -> &'static str {
    if code.starts_with("sh") {
        "SH_"
    } else if code.starts_with("sz") {
        "SZ_"
    } else {
        "US_"
    }
}
fn quote_utc(code: &str, time: &str) -> Option<i64> {
    use chrono::TimeZone;
    let parsed = chrono::NaiveDateTime::parse_from_str(
        time,
        if code.starts_with("us") {
            "%Y-%m-%d %H:%M:%S"
        } else {
            "%Y%m%d%H%M%S"
        },
    )
    .ok()?;
    let tz = if code.starts_with("us") {
        chrono_tz::America::New_York
    } else {
        chrono_tz::Asia::Shanghai
    };
    tz.from_local_datetime(&parsed)
        .earliest()
        .map(|at| at.timestamp())
}
fn minute(text: &str) -> Option<u16> {
    if text.len() != 4 || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let hour = text[..2].parse::<u16>().ok()?;
    let min = text[2..].parse::<u16>().ok()?;
    (hour < 24 && min < 60).then_some(hour * 60 + min)
}

fn parse_snapshot(code: &str, key: &str, bytes: &[u8], now: i64) -> Result<Quote, String> {
    let value: Value = serde_json::from_slice(bytes).map_err(|_| crate::tr!("行情响应不是有效 JSON", "Quote response is not valid JSON"))?;
    if value.get("code").and_then(Value::as_i64) != Some(0) {
        return Err(crate::tr!("数据源未返回有效行情，请检查代码", "No valid quote returned; check the symbol").into());
    }
    let block = value
        .get("data")
        .and_then(|data| data.get(key))
        .ok_or(crate::tr!("数据源没有此代码，请核对代码或稍后重试", "Symbol not found; check it or try again shortly"))?;
    let fields = block
        .get("qt")
        .and_then(|q| q.get(key))
        .and_then(Value::as_array)
        .ok_or(crate::tr!("数据源未返回价格；保留旧行情", "No price returned; previous quote kept"))?;
    if !field(fields, 2)?.eq_ignore_ascii_case(&key[2..]) {
        return Err(crate::tr!("数据源返回的证券标识不匹配，未更新行情", "Returned symbol does not match; quote not updated").into());
    }
    let price = fields
        .get(3)
        .and_then(finite)
        .filter(|n| *n > 0.0)
        .ok_or(crate::tr!("数据源现价无效", "The source returned an invalid current price"))?;
    let previous = fields
        .get(4)
        .and_then(finite)
        .filter(|n| *n > 0.0)
        .ok_or(crate::tr!("数据源昨收无效", "The source returned an invalid previous close"))?;
    let name = field(fields, 1)?.to_owned();
    let source_time = field(fields, 30)?.to_owned();
    let quote_day = if code.starts_with("us") {
        source_time.get(..10).unwrap_or("").replace('-', "")
    } else {
        source_time.get(..8).unwrap_or("").into()
    };
    let data = block.get("data").ok_or(crate::tr!("数据源没有分时数据", "No intraday data returned"))?;
    let day = data
        .get("date")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    if chrono::NaiveDate::parse_from_str(&day, "%Y%m%d").is_err() {
        return Err(crate::tr!("分时数据缺少有效交易日期", "Intraday data has no valid trading date").into());
    }
    let mut points = Vec::new();
    if day == quote_day {
        if let Some(rows) = data.get("data").and_then(Value::as_array) {
            if rows.len() > MAX_POINTS {
                return Err(crate::tr!("分时点数量超过限制", "Too many intraday data points").into());
            }
            let mut ordered = BTreeMap::new();
            for row in rows {
                let Some(text) = row.as_str() else {
                    continue;
                };
                let mut parts = text.split_whitespace();
                let Some(at) = parts.next().and_then(minute) else {
                    continue;
                };
                let Some(price) = parts
                    .next()
                    .and_then(|s| s.parse::<f64>().ok())
                    .filter(|n| n.is_finite() && *n > 0.0)
                else {
                    continue;
                };
                ordered.insert(at, price);
            }
            points = ordered
                .into_iter()
                .map(|(minute, price)| Point { minute, price })
                .collect();
            if !rows.is_empty() && points.is_empty() {
                return Err(crate::tr!("分时数据格式无法识别，保留最近真实行情", "Intraday data could not be parsed; last real quote kept").into());
            }
        }
    }
    let market_status = block
        .get("qt")
        .and_then(|q| q.get("market"))
        .and_then(Value::as_array)
        .and_then(|a| a.first())
        .and_then(Value::as_str)
        .and_then(|s| s.split('|').find(|s| s.starts_with(market_prefix(code))))
        .and_then(|s| s.splitn(3, '_').nth(2))
        .unwrap_or("交易状态未提供")
        .to_owned();
    let quote = Quote {
        code: code.into(),
        name,
        price,
        previous,
        change: fields.get(31).and_then(finite).ok_or(crate::tr!("数据源涨跌额无效", "The source returned an invalid price change"))?,
        percent: fields.get(32).and_then(finite).ok_or(crate::tr!("数据源涨跌幅无效", "The source returned an invalid percentage change"))?,
        currency: if code.starts_with("us") { "USD" } else { "CNY" }.into(),
        source_utc: quote_utc(code, &source_time),
        source_time,
        day,
        market_status,
        delayed: fields.first().and_then(Value::as_str) == Some("delay"),
        points,
        fetched_at: now,
    };
    if !quote.valid() {
        return Err(crate::tr!("行情内容未通过校验；保留最近真实数据", "Quote validation failed; last real quote kept").into());
    }
    Ok(quote)
}

fn request(agent: &ureq::Agent, url: &str, cancel: &AtomicBool) -> Result<Vec<u8>, String> {
    if cancel.load(Ordering::Acquire) {
        return Err(crate::tr!("行情读取已取消", "Quote fetch cancelled").into());
    }
    let response = agent
        .get(url)
        .set("User-Agent", concat!("Daozai/", env!("CARGO_PKG_VERSION"), " MarketWatch"))
        .call()
        .map_err(|error| match error {
            ureq::Error::Status(status, _) => crate::tr!("行情服务返回 HTTP {status}", "Quote service returned HTTP {status}";),
            _ => crate::tr!("行情网络连接失败或超时", "Quote connection failed or timed out").into(),
        })?;
    let mut body = Vec::new();
    response
        .into_reader()
        .take((MAX_BODY + 1) as u64)
        .read_to_end(&mut body)
        .map_err(|_| crate::tr!("行情响应读取失败", "Could not read the quote response"))?;
    if body.len() > MAX_BODY {
        return Err(crate::tr!("行情响应超过大小限制", "Quote response exceeds the size limit").into());
    }
    if cancel.load(Ordering::Acquire) {
        return Err(crate::tr!("行情读取已取消", "Quote fetch cancelled").into());
    }
    Ok(body)
}
fn us_exchange_key(code: &str, body: &[u8]) -> Result<String, String> {
    // GBK quote names are deliberately not decoded: only the provider's ASCII
    // exchange-qualified symbol is needed. Human names come from JSON below.
    let prefix = format!("v_{code}=");
    let body = body
        .split(|b| *b == b';')
        .find(|line| line.starts_with(prefix.as_bytes()))
        .ok_or(crate::tr!("美股代码没有有效行情", "No valid quote for this US ticker"))?;
    let value = body
        .splitn(2, |b| *b == b'=')
        .nth(1)
        .ok_or(crate::tr!("美股代码响应无效", "Invalid US ticker response"))?;
    let symbol = value
        .split(|b| *b == b'~')
        .nth(2)
        .and_then(|v| std::str::from_utf8(v).ok())
        .ok_or(crate::tr!("数据源未返回美股交易所标识", "The source did not identify the US exchange"))?;
    // .A is an exchange suffix only in this provider field; user tickers may use it as a share class.
    let provider_ticker = symbol.strip_suffix(".A").unwrap_or(symbol);
    let normalized = normalize_symbol(&format!("us{provider_ticker}"))?;
    if normalized != code
        || symbol.len() > 24
        || !symbol
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
        || !symbol.contains('.')
    {
        return Err(crate::tr!("美股交易所标识无法确认，请核对代码", "Could not verify the US exchange; check the ticker").into());
    }
    Ok(format!("us{symbol}"))
}
fn fetch_one(agent: &ureq::Agent, code: &str, cancel: &AtomicBool) -> Result<Quote, String> {
    let (path, key) = if code.starts_with("us") {
        let body = request(agent, &format!("https://qt.gtimg.cn/q={code}"), cancel)?;
        ("UsMinute", us_exchange_key(code, &body)?)
    } else {
        ("minute", code.to_owned())
    };
    let body = request(
        agent,
        &format!("https://web.ifzq.gtimg.cn/appstock/app/{path}/query?code={key}"),
        cancel,
    )?;
    parse_snapshot(code, &key, &body, chrono::Utc::now().timestamp())
}
fn fetch_batch(codes: &[String], cancel: &AtomicBool) -> Vec<(String, Result<Quote, String>)> {
    let agent = ureq::AgentBuilder::new()
        .try_proxy_from_env(false)
        .redirects(0)
        .timeout_connect(Duration::from_secs(3))
        .timeout(Duration::from_secs(7))
        .build();
    let start = Instant::now();
    let mut results = Vec::new();
    for code in codes {
        if cancel.load(Ordering::Acquire) {
            break;
        }
        let result = if start.elapsed() > Duration::from_secs(35) {
            Err(crate::tr!("本批刷新已超时，请稍后重试", "This refresh timed out; try again shortly").into())
        } else {
            fetch_one(&agent, code, cancel)
        };
        results.push((code.clone(), result));
    }
    results
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "explicit read-only public market endpoint probe; no account or trading"]
    fn market_public_source_probe() {
        let codes = vec!["sh000001".to_owned(), "usAAPL".to_owned()];
        let results = fetch_batch(&codes, &AtomicBool::new(false));
        assert_eq!(results.len(), 2);
        for (code, result) in results {
            let quote = result.unwrap_or_else(|error| panic!("{code}: {error}"));
            assert!(quote.price > 0.0 && quote.source_utc.is_some());
            println!(
                "{code}: source time {}, {} real minute points",
                quote.source_time,
                quote.points.len()
            );
        }
    }
    fn fixture(code: &str, key: &str, us: bool) -> Vec<u8> {
        let mut qt = vec![Value::String(String::new()); 35];
        for (i, s) in [
            (0, if us { "delay" } else { "1" }),
            (1, "测试行情"),
            (2, if us { "AAPL.OQ" } else { "000001" }),
            (3, "101.5"),
            (4, "100"),
            (
                30,
                if us {
                    "2026-12-02 16:00:01"
                } else {
                    "20261203100101"
                },
            ),
            (31, "1.5"),
            (32, "1.5"),
        ] {
            qt[i] = Value::String(s.into());
        }
        let value = serde_json::json!({"code":0,"data":{key:{"data":{"date":if us{"20261202"}else{"20261203"},"data":["0930 100 12","0931 101.5 15","bad row","0931 101.6 20"]},"qt":{key:qt,"market":[format!("2026|{}_open_交易中",if us{"US"}else{"SH"})]}}}});
        let _ = code;
        serde_json::to_vec(&value).unwrap()
    }
    #[test]
    fn market_symbols_are_explicit_and_cannot_escape_the_endpoint() {
        for (raw, expected) in [
            ("SH600519", "sh600519"),
            (" sz000001 ", "sz000001"),
            ("aapl", "usAAPL"),
            ("usAAPL.OQ", "usAAPL"),
            ("BRK.B", "usBRK.B"),
            ("SHOP", "usSHOP"),
            ("usb", "usUSB"),
        ] {
            assert_eq!(normalize_symbol(raw).unwrap(), expected);
        }
        for bad in [
            "600519",
            "https://example.com",
            "AAPL?x=1",
            "usAAPL/../../",
            "sz123",
            "上海",
            "",
            "usAAPL\n?q",
        ] {
            assert!(normalize_symbol(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn market_class_a_tickers_survive_normalization_and_provider_exchange_suffixes() {
        for raw in ["BRK.A", "usBRK.A", "US:BRK.A", "usBRK.A.N"] {
            assert_eq!(normalize_symbol(raw).unwrap(), "usBRK.A", "{raw}");
        }
        assert_eq!(
            us_exchange_key("usBRK.A", b"v_usBRK.A=\"200~Berkshire~BRK.A.N~100\";")
                .unwrap(),
            "usBRK.A.N"
        );
        assert_eq!(
            us_exchange_key("usTEST", b"v_usTEST=\"200~Example~TEST.A~100\";").unwrap(),
            "usTEST.A",
            "provider exchange suffixes must still be resolved independently of share classes"
        );
    }

    #[test]
    fn market_feedback_and_observation_labels_follow_english_language() {
        let language = if crate::locale::is_english() {
            crate::locale::Language::English
        } else {
            crate::locale::Language::Chinese
        };
        crate::locale::set(crate::locale::Language::English);
        let quote = parse_snapshot(
            "sh000001",
            "sh000001",
            &fixture("sh000001", "sh000001", false),
            1000,
        )
        .unwrap();
        assert_eq!(quote.market_status, "交易中", "keep the provider observation intact");
        assert_eq!(quote.market_status_label(), "Trading");
        assert_eq!(quote.freshness(1400), "Cached");
        let mut state = State::new(Config::default(), BTreeMap::new());
        state.input = "bad?".into();
        state.add();
        assert!(state.status().0.starts_with("Use a US ticker"));
        assert!(state.source_label().starts_with("Tencent public quotes"));
        crate::locale::set(language);
    }

    #[test]
    fn market_parses_provider_quotes_and_real_minute_coordinates() {
        let quote = parse_snapshot(
            "sh000001",
            "sh000001",
            &fixture("sh000001", "sh000001", false),
            1,
        )
        .unwrap();
        assert_eq!(quote.price, 101.5);
        assert_eq!(quote.points.len(), 2);
        assert_eq!(quote.points[0].minute, 570);
        assert_eq!(quote.points[1].price, 101.6);
        let us = parse_snapshot(
            "usAAPL",
            "usAAPL.OQ",
            &fixture("usAAPL", "usAAPL.OQ", true),
            1,
        )
        .unwrap();
        assert!(us.delayed);
        assert_eq!(us.currency, "USD");
        assert!(us.source_utc.is_some());
        assert_eq!(us.market_status, "交易中");
        assert!(
            parse_snapshot("usAAPL", "wrong", &fixture("usAAPL", "usAAPL.OQ", true), 1).is_err()
        );
    }
    #[test]
    fn market_missing_price_and_mismatched_trading_day_do_not_invent_a_chart() {
        let mut data: Value =
            serde_json::from_slice(&fixture("sh000001", "sh000001", false)).unwrap();
        data["data"]["sh000001"]["data"]["date"] = serde_json::json!("20261202");
        assert!(parse_snapshot(
            "sh000001",
            "sh000001",
            &serde_json::to_vec(&data).unwrap(),
            1
        )
        .unwrap()
        .points
        .is_empty());
        data["data"]["sh000001"]["qt"]["sh000001"][3] = serde_json::json!("NaN");
        assert!(parse_snapshot(
            "sh000001",
            "sh000001",
            &serde_json::to_vec(&data).unwrap(),
            1
        )
        .is_err());
    }
    #[test]
    fn market_us_exchange_comes_from_source_without_decoding_or_guessing_names() {
        assert_eq!(
            us_exchange_key("usAAPL", b"v_usAAPL=\"200~\xff\xfe~AAPL.OQ~100\";").unwrap(),
            "usAAPL.OQ"
        );
        assert!(us_exchange_key("usAAPL", b"v_usAAPL=\"200~Apple~OTHER.N~100\";").is_err());
        assert!(us_exchange_key("usAAPL", b"v_usAAPL=\"200~Apple~AAPL~100\";").is_err());
    }
    #[test]
    fn market_hidden_and_stale_epoch_results_are_discarded() {
        let mut state = State::new(Config::default(), BTreeMap::new());
        let quote = parse_snapshot(
            "sh000001",
            "sh000001",
            &fixture("sh000001", "sh000001", false),
            1,
        )
        .unwrap();
        state.apply(Batch {
            epoch: 0,
            results: vec![("sh000001".into(), Ok(quote.clone()))],
        });
        assert!(state.quotes.is_empty());
        state.visible = true;
        state.invalidate();
        state.apply(Batch {
            epoch: 0,
            results: vec![("sh000001".into(), Ok(quote))],
        });
        assert!(state.quotes.is_empty());
        assert!(
            state.job.is_none(),
            "constructing the watchlist does not connect"
        );
    }
    #[test]
    fn market_config_round_trips_and_clock_changes_mark_cached_observations() {
        let mut config = Config {
            symbols: vec!["SH600519".into(), "sh600519".into(), "invalid?".into()],
            selected: "bad".into(),
            auto_refresh: false,
        };
        config.normalize();
        assert_eq!(config.symbols, ["sh600519"]);
        assert_eq!(config.selected, "sh600519");
        assert!(!config.auto_refresh);
        assert_eq!(
            serde_json::from_str::<Config>(&serde_json::to_string(&config).unwrap()).unwrap(),
            config
        );
        let quote = parse_snapshot(
            "sh000001",
            "sh000001",
            &fixture("sh000001", "sh000001", false),
            1000,
        )
        .unwrap();
        assert_eq!(quote.freshness(1400), "缓存");
        assert_eq!(quote.freshness(0), "缓存");
    }
    #[test]
    fn market_failed_save_stays_visible_ahead_of_success_text_and_quote_errors() {
        let directory = std::env::temp_dir().join(format!(
            "daozai-market-save-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let blocked = directory.join("blocked");
        std::fs::write(&blocked, b"preserved fixture").unwrap();
        let mut state = State::new(Config::default(), BTreeMap::new());
        state
            .errors
            .insert(state.selected().into(), "网络超时".into());
        state.save_to(&blocked.join("market-watch.json"));
        state.message = "已移除自选代码".into();
        let (message, error) = state.status();
        assert!(error && message.starts_with("无法创建行情设置目录"));
        assert!(
            message.contains("网络超时"),
            "complete feedback also retains the current quote error"
        );
        assert_eq!(std::fs::read(&blocked).unwrap(), b"preserved fixture");
        let valid = directory.join("market-watch.json");
        state.save_to(&valid);
        assert!(state.save_error.is_none());
        assert_eq!(state.status(), ("网络超时".into(), true));
        let saved: Saved = serde_json::from_slice(&std::fs::read(valid).unwrap()).unwrap();
        assert_eq!(saved.config, state.config);
        std::fs::remove_dir_all(directory).unwrap();
    }
}
