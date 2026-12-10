//! 状态栏上的 SOL 价格（`editor.solPrice`，默认关闭）：开着时后台每分钟取一次最新价，各窗口的
//! 状态栏共用。
//!
//! 先问 Binance，失败再问 `CoinGecko`。取不到时继续显示上一次的价格并灰掉：空着比旧价格更容易
//! 让人误以为价格没变。

use std::time::{Duration, SystemTime};

use winc_config::Json;

use super::*;

/// 两次取价之间的间隔。
const REFRESH: Duration = Duration::from_secs(60);

/// 一次请求最长的等待时间（秒）。
const TIMEOUT_SECS: u64 = 8;

/// 响应长度的上限（字节）：两个接口的响应都只有几百字节。
const RESPONSE_LIMIT: u64 = 64 * 1024;

/// 解析一个数据源的响应。
type Parse = fn(&Json) -> Option<Quote>;

/// 数据源：名字、网址和解析响应的函数，按顺序尝试。
const SOURCES: &[(&str, &str, Parse)] = &[
    (
        "Binance",
        "https://api.binance.com/api/v3/ticker/24hr?symbol=SOLUSDT",
        binance,
    ),
    (
        "CoinGecko",
        "https://api.coingecko.com/api/v3/simple/price?ids=solana&vs_currencies=usd&include_24hr_change=true",
        coingecko,
    ),
];

/// 取到的一次价格（美元）。
#[derive(Debug, Clone, PartialEq)]
pub struct Quote {
    /// 最新价。
    pub price: f64,
    /// 24 小时涨跌幅（百分数）；数据源没有给出时为 `None`。
    pub change: Option<f64>,
    /// 24 小时最高价和最低价；数据源没有给出时为 `None`。
    pub range: Option<(f64, f64)>,
    /// 数据源的名字。
    pub source: &'static str,
    /// 取到的时刻。
    pub at: SystemTime,
}

/// 各窗口共用的价格状态。
#[derive(Debug, Default)]
pub struct SolPrice {
    /// 最近一次取到的价格；还没取到过时为 `None`。
    pub quote: Option<Quote>,
    /// 最近一次取价失败的原因；成功后清掉。有值时 `quote` 是旧的。
    pub error: Option<String>,
    /// 是否有一次取价正在进行：定时和点击同时到来时只发一个请求。
    running: bool,
    /// 关闭时是否已经记过跳过的日志：每关闭一次只记一条，不每分钟都写。
    skip_logged: bool,
}

impl SolPrice {
    /// 状态栏上的文字，例如「SOL $182.34 +2.15%」；还没取到过价格时为 `None`。
    pub fn label(&self) -> Option<String> {
        let quote = self.quote.as_ref()?;
        let mut label = format!("SOL ${:.2}", quote.price);
        if let Some(change) = quote.change {
            label.push(' ');
            label.push_str(&percent(change));
        }
        Some(label)
    }

    /// 价格的走向：涨（含持平）为 `Some(true)`，跌为 `Some(false)`；价格是旧的或没有涨跌幅时为
    /// `None`，按灰色显示。
    pub fn rising(&self) -> Option<bool> {
        if self.error.is_some() {
            return None;
        }
        Some(self.quote.as_ref()?.change? >= 0.0)
    }
}

/// 带符号、两位小数的百分数，例如「+2.15%」「-0.30%」。
pub fn percent(change: f64) -> String {
    format!("{change:+.2}%")
}

/// 解析 Binance 的 24 小时行情；数字在响应里是字符串。
fn binance(json: &Json) -> Option<Quote> {
    let number = |key: &str| {
        let value = json.get(key)?;
        (value.as_str().and_then(|s| s.parse().ok())).or_else(|| value.as_number())
    };
    let range = number("highPrice").zip(number("lowPrice"));
    quote(
        number("lastPrice")?,
        number("priceChangePercent"),
        range,
        "Binance",
    )
}

/// 解析 `CoinGecko` 的简单价格；没有最高价和最低价。
fn coingecko(json: &Json) -> Option<Quote> {
    let sol = json.get("solana")?;
    let price = sol.get("usd")?.as_number()?;
    let change = sol.get("usd_24h_change").and_then(Json::as_number);
    quote(price, change, None, "CoinGecko")
}

/// 价格是有限的正数时组成一次价格，否则为 `None`；涨跌幅、最高最低价不是有限数时去掉。
fn quote(
    price: f64,
    change: Option<f64>,
    range: Option<(f64, f64)>,
    source: &'static str,
) -> Option<Quote> {
    (price.is_finite() && price > 0.0).then(|| Quote {
        price,
        change: change.filter(|c| c.is_finite()),
        range: range.filter(|(high, low)| high.is_finite() && low.is_finite()),
        source,
        at: SystemTime::now(),
    })
}

/// 按顺序问各数据源，返回第一个取到的价格。
///
/// # Errors
///
/// 都取不到时返回最后一个数据源失败的原因。
fn fetch() -> Result<Quote, String> {
    let mut error = String::new();
    for &(name, url, parse) in SOURCES {
        let result = crate::web::fetch(url, TIMEOUT_SECS, Some(RESPONSE_LIMIT))
            .map_err(|failure| failure.message())
            .and_then(|body| {
                let text = String::from_utf8_lossy(&body);
                (Json::parse(&text).as_ref().and_then(parse))
                    .ok_or_else(|| crate::web::Failure::Invalid.message())
            });
        match result {
            Ok(quote) => return Ok(quote),
            Err(e) => {
                eprintln!("winc: SOL 价格：{name} 失败：{e}");
                error = format!("{name}: {e}");
            }
        }
    }
    Err(error)
}

impl Winc {
    /// 启动定时取价的线程：立即一次，之后每 [`REFRESH`] 一次，经 [`UserEvent::SolPriceTick`]
    /// 交给事件循环。不能新建窗口（临时打开、测量）或没有事件循环时不启动。
    pub fn start_sol_price(&self) {
        let (Some(_), Some(proxy)) = (&self.template, self.proxy.clone()) else {
            return;
        };
        std::thread::spawn(move || {
            loop {
                let tick = Envelope {
                    to: Recipient::Active,
                    event: UserEvent::SolPriceTick,
                };
                if proxy.send_event(tick).is_err() {
                    return;
                }
                std::thread::sleep(REFRESH);
            }
        });
    }

    /// 定时或点击触发的取价：设置开着、没有正在进行的取价时在后台取一次，结果经
    /// [`UserEvent::SolPriceFetched`] 交回。设置是各窗口同步的，看哪个窗口都一样。
    pub(super) fn sol_price_tick(&mut self) {
        let on = (self.windows.first()).is_some_and(|slot| slot.app.sol_price_enabled());
        let mut state = self.shared.sol_price.borrow_mut();
        if !on {
            if !std::mem::replace(&mut state.skip_logged, true) {
                eprintln!("winc: SOL 价格：设置 editor.solPrice 已关闭，跳过取价");
            }
            return;
        }
        state.skip_logged = false;
        let Some(proxy) = self.proxy.clone() else {
            return;
        };
        if std::mem::replace(&mut state.running, true) {
            return;
        }
        std::thread::spawn(move || {
            let fetched = Envelope {
                to: Recipient::Active,
                event: UserEvent::SolPriceFetched(fetch()),
            };
            let _ = proxy.send_event(fetched);
        });
    }

    /// 收下后台取价的结果，重画各窗口的状态栏。
    pub(super) fn sol_price_fetched(&mut self, result: Result<Quote, String>) {
        {
            let mut state = self.shared.sol_price.borrow_mut();
            state.running = false;
            match result {
                Ok(quote) => {
                    state.quote = Some(quote);
                    state.error = None;
                }
                Err(e) => state.error = Some(e),
            }
        }
        for slot in &mut self.windows {
            slot.app.request_redraw();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str, parse: Parse) -> Option<Quote> {
        parse(&Json::parse(text)?)
    }

    #[test]
    fn binance_numbers_are_strings() {
        let text = r#"{"symbol":"SOLUSDT","lastPrice":"182.34000000","priceChangePercent":"-1.234","highPrice":"190.00","lowPrice":"175.5"}"#;
        let quote = parse(text, binance).unwrap();
        assert_eq!(quote.price, 182.34);
        assert_eq!(quote.change, Some(-1.234));
        assert_eq!(quote.range, Some((190.0, 175.5)));
        assert_eq!(quote.source, "Binance");
    }

    #[test]
    fn coingecko_has_no_range() {
        let text = r#"{"solana":{"usd":182.5,"usd_24h_change":2.5}}"#;
        let quote = parse(text, coingecko).unwrap();
        assert_eq!(
            (quote.price, quote.change, quote.range),
            (182.5, Some(2.5), None)
        );
    }

    /// 价格缺失、不是正数或无法解析时不算取到；涨跌幅缺失时只是没有涨跌幅。
    #[test]
    fn unusable_prices_are_rejected() {
        assert!(parse(r#"{"code":-1121,"msg":"Invalid symbol."}"#, binance).is_none());
        assert!(parse(r#"{"lastPrice":"0"}"#, binance).is_none());
        assert!(parse(r#"{"lastPrice":"abc"}"#, binance).is_none());
        assert!(parse(r#"{"solana":{}}"#, coingecko).is_none());
        let quote = parse(r#"{"lastPrice":"1.5"}"#, binance).unwrap();
        assert_eq!((quote.change, quote.range), (None, None));
    }

    /// 文字带两位小数和涨跌幅；取价失败后价格仍然显示，但不再分涨跌。
    #[test]
    fn the_label_keeps_the_last_price_after_a_failure() {
        let mut state = SolPrice::default();
        assert_eq!(state.label(), None);
        state.quote = quote(182.346, Some(2.0), None, "Binance");
        assert_eq!(state.label().as_deref(), Some("SOL $182.35 +2.00%"));
        assert_eq!(state.rising(), Some(true));
        state.quote = quote(182.0, Some(-0.3), None, "Binance");
        assert_eq!(state.label().as_deref(), Some("SOL $182.00 -0.30%"));
        assert_eq!(state.rising(), Some(false));
        state.error = Some("timeout".into());
        assert_eq!(state.label().as_deref(), Some("SOL $182.00 -0.30%"));
        assert_eq!(state.rising(), None);
    }
}
