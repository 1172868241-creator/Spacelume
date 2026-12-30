//! 索引分页视口（`RowRange`）与导航/分析页模型。
//!
//! 范围：不涉及 `PrivateSpace` 隐私空间，分页缓存与当前帧判定均不携带隐私字段或参数。
//!
//! 内部视图状态，不需要 serde。

use crate::error::SpacelumeError;

use super::models::Snapshot;

/// 视口覆盖的逻辑行号范围（浮点像素，防缩放整块跳动）。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RowRange {
    pub first: i32,
    pub start: i32,
    pub end: i32,
    pub offset: f64,
}

impl RowRange {
    /// 视口行号范围：`offset` 先夹到 `[0, count*height - viewport]`；
    /// `first = clamp(floor(offset/height), 0, count-1)`；
    /// `start = max(0, first-2)`；`end = min(count, ceil((offset+viewport)/height)+2)`。
    ///
    /// 边界：浮点夹取写成等价的显式 max/min，并用饱和转换防极端参数溢出
    /// （NaN/超大值不依赖未检查转换）。
    pub fn new(count: i32, height: f64, viewport: f64, offset: f64) -> Self {
        let count_f = f64::from(count);
        let max_offset = count_f * height - viewport;
        let offset = if max_offset.is_nan() {
            offset
        } else if max_offset < 0.0 {
            if offset.is_nan() {
                0.0
            } else {
                offset.max(0.0).min(max_offset)
            }
        } else {
            offset.max(0.0).min(max_offset)
        };
        let raw_first = (offset / height).floor();
        let first = if raw_first.is_nan() {
            0
        } else {
            raw_first.max(0.0).min((count - 1).max(0) as f64) as i32
        };
        let start = (first - 2).max(0);
        let raw_end = ((offset + viewport) / height).ceil() + 2.0;
        let capped = raw_end.min(count_f);
        let end = if capped.is_nan() {
            0
        } else {
            // 负数/超大值饱和到 i32 范围
            capped.clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
        };
        RowRange {
            first,
            start,
            end,
            offset,
        }
    }

    /// 把目标索引夹到 `[0, count-1]`（count 为 0 时 0）。
    pub fn target(count: i32, current: i32, delta: i32) -> i32 {
        let upper = i64::from(count - 1).min(i64::from(current) + i64::from(delta));
        upper.max(0) as i32
    }
}

/// 每帧稳定的卷与对象身份；滚动位置与焦点随导航帧恢复。
#[derive(Clone, Debug, PartialEq)]
pub struct NavFrame {
    pub volume: String,
    pub path: String,
    pub key: String,
    pub category: String,
    pub owner: String,
    pub label: String,
    pub query: String,
    pub focus: String,
    pub mode: String,
    pub bytes: Option<i64>,
    pub page: i32,
    pub size: i32,
    pub scroll_y: f64,
    pub by_name: bool,
    pub generation: i64,
}

impl Default for NavFrame {
    fn default() -> Self {
        Self {
            volume: String::new(),
            path: String::new(),
            key: String::new(),
            category: String::new(),
            owner: String::new(),
            label: String::new(),
            query: String::new(),
            focus: String::new(),
            mode: "folder".to_owned(),
            bytes: None,
            page: 0,
            size: 0,
            scroll_y: 0.0,
            by_name: false,
            generation: 0,
        }
    }
}

impl NavFrame {
    /// 拷贝导航帧。
    pub fn copy(&self) -> Self {
        self.clone()
    }

    /// 标题：`label` 非空取 `label`；否则 `path` 字符数不超过 3 取整串，否则取 `paths::file_name(path)`。
    pub fn caption(&self) -> String {
        if !self.label.is_empty() {
            self.label.clone()
        } else if self.path.chars().count() <= 3 {
            self.path.clone()
        } else {
            super::paths::file_name(&self.path).to_owned()
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AnalysisRow {
    pub volume: String,
    pub name: String,
    pub path: String,
    pub key: String,
    pub category: String,
    pub owner: String,
    pub role: String,
    pub reason: String,
    pub related: String,
    pub mode: String,
    pub bytes: Option<i64>,
    pub logical: Option<i64>,
    pub directory: bool,
    pub blocked: bool,
}

impl Default for AnalysisRow {
    fn default() -> Self {
        Self {
            volume: String::new(),
            name: String::new(),
            path: String::new(),
            key: String::new(),
            category: String::new(),
            owner: String::new(),
            role: String::new(),
            reason: String::new(),
            related: String::new(),
            mode: "folder".to_owned(),
            bytes: None,
            logical: None,
            directory: false,
            blocked: false,
        }
    }
}

impl AnalysisRow {
    /// 行标识：`key|path|owner`。
    pub fn token(&self) -> String {
        format!("{}|{}|{}", self.key, self.path, self.owner)
    }
}

/// 搜索/对象页的分页缓存。
///
/// 不携带隐私空间（`PrivateSpace`）字段与参数。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AnalysisPage {
    pub items: Vec<AnalysisRow>,
    pub total: i32,
    pub note: String,
    pub can_accelerate: bool,
    pub start: i32,
    pub stamp: String,
}

impl AnalysisPage {
    /// 判断分页缓存是否仍对应当前搜索帧。
    pub fn current(
        &self,
        data: &Snapshot,
        read: &NavFrame,
        active: Option<&NavFrame>,
        text: &str,
    ) -> bool {
        if read.mode != "search" {
            return false;
        }
        let Some(active) = active else {
            return false;
        };
        active.mode == "search"
            && read.by_name == active.by_name
            && read.query == active.query
            && read.query == text
            && self.stamp == Self::read_stamp(data, read)
    }

    /// 当前帧涉及的卷（搜索模式=全部卷，否则仅 `frame.volume`）的
    /// `id:generation:revision:online:connection_pending:(index_error 存在)` 以 `|` 连接。
    /// 布尔以 `"True"`/`"False"` 文本表示（卷 `id` 与 `frame.volume` 区分大小写比较）。
    pub fn read_stamp(data: &Snapshot, frame: &NavFrame) -> String {
        let mut parts = Vec::new();
        for v in &data.volumes {
            if frame.mode == "search" || v.id == frame.volume {
                parts.push(format!(
                    "{}:{}:{}:{}:{}:{}",
                    v.id,
                    v.generation,
                    v.revision,
                    cs_bool(v.online),
                    cs_bool(v.connection_pending),
                    cs_bool(v.index_error.is_some()),
                ));
            }
        }
        parts.join("|")
    }

    /// 取 `index` 处的行（仅当 `index` 在 `[start, start+items.len())` 内）。
    pub fn at(&self, index: i32) -> Option<&AnalysisRow> {
        if index >= self.start {
            let offset = (index - self.start) as usize;
            self.items.get(offset)
        } else {
            None
        }
    }

    /// 返回缺失的整页号，-1 表示不需要补页。
    ///
    /// `size <= 0` 时返回 -1（不除零 panic）。
    pub fn missing(&self, range: &RowRange, size: i32) -> i32 {
        if self.items.len() as i32 == self.total {
            return -1;
        }
        if size <= 0 {
            return -1;
        }
        if self.at(range.first).is_none() {
            return range.first / size;
        }
        if range.start < self.start {
            return (self.start - 1) / size;
        }
        let end = self.start as i64 + self.items.len() as i64;
        if i64::from(range.end) + 6 > end && end < i64::from(self.total) {
            return (end / i64::from(size)) as i32;
        }
        -1
    }

    /// 合并相邻/前置页或整体替换，再按视口范围裁剪缓存。
    ///
    /// `size <= 0` 返回 `InvalidData("索引分页大小无效。")`；批次总数/条数不匹配返回
    /// `InvalidData("索引已变化，请刷新后重试。")`。
    pub fn include(
        &mut self,
        batch: AnalysisPage,
        number: i32,
        size: i32,
        range: &RowRange,
    ) -> Result<(), SpacelumeError> {
        if size <= 0 {
            return Err(SpacelumeError::InvalidData("索引分页大小无效。".to_owned()));
        }
        let first = i64::from(number) * i64::from(size);
        let expected = i64::from(size).min(i64::from(self.total) - first);
        if batch.total != self.total || batch.items.len() as i64 != expected {
            return Err(SpacelumeError::InvalidData(
                "索引已变化，请刷新后重试。".to_owned(),
            ));
        }
        let items_len = self.items.len() as i64;
        if first == i64::from(self.start) + items_len {
            self.items.extend(batch.items);
        } else if first + batch.items.len() as i64 == i64::from(self.start) {
            self.items.splice(0..0, batch.items);
            self.start = first as i32;
        } else {
            self.start = first as i32;
            self.items = batch.items;
        }
        let lower = (range.start / size - 1).max(0).saturating_mul(size);
        let upper = ((i64::from(range.end) / i64::from(size) + 2) * i64::from(size))
            .min(i64::from(self.total)) as i32;
        // 裁剪时使用夹取：lower 超过缓存长度就清空，upper 低于 start 时截断为 0；
        // 无论连续分页还是整页替换到远处，都不越界 panic。
        if lower > self.start {
            let drop = (lower - self.start) as usize;
            if drop >= self.items.len() {
                self.items.clear();
            } else {
                self.items.drain(0..drop);
            }
            self.start = lower;
        }
        if upper < self.start + self.items.len() as i32 {
            let keep = (upper - self.start).max(0) as usize;
            self.items.truncate(keep);
        }
        Ok(())
    }
}

fn cs_bool(value: bool) -> &'static str {
    if value { "True" } else { "False" }
}

#[cfg(test)]
mod tests;
