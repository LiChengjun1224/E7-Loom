use serde::Serialize;

use crate::item::ItemKind;

/// 一条支撑/反对某个检测判定的证据。
///
/// Why: 模板匹配的单个分数不能等价于「语义识别正确」。这里把每个候选
///      的判定依据显式记下来——图标得分多少、购买按钮有没有定位到、
///      是否只是「可疑」。回放与失败工件就能回答「这个目标凭什么被执行，
///      又凭什么被拒绝」，而不是只留下一个无从复核的布尔结果。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Evidence {
    /// 证据类别（图标模板 / 购买按钮几何 / 可疑标记…）。
    pub kind: EvidenceKind,
    /// 该项证据的强度（0.0–1.0；无分数证据用 0.0）。
    pub score: f32,
    /// 人可读的判定理由（进审计 / 工件）。
    pub reason: String,
}

/// 证据类别。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceKind {
    /// 图标模板匹配得分。
    IconTemplate,
    /// 购买按钮成功定位。
    BuyButtonLocated,
    /// Android `catalog.lua` 的行颜色规则命中（`shop.holy` / `shop.mystery`）。
    ///
    /// 这条证据意味着目标来自「颜色快路径」：没有再跑整块 ROI 的模板搜索，
    /// 购买入口是由行锚点 + `relative(440,55)` 推出来的。
    RowColorRule,
    /// 分数或按钮不足，只能算「可疑」而非「确认」。
    Suspect,
}

/// 单个候选目标的判定等级。
///
/// 只读扫描结果分四档，状态机据此决定「可执行 / 仅记录 / 暂停」，
/// 而不是把所有非空候选都当成可点击目标。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    /// 多证据满足阈值，可执行危险动作。
    Confirmed,
    /// 有可展示的信号但不足以执行（分数不足或按钮缺失），只记录不点击。
    Probable,
    /// 判定依据不足，无法给出结论（由调用方决定保守处理）。
    Unknown,
    /// 帧本身无效（截图链路 / 尺寸异常），不能作为识别依据。
    /// 默认取 InvalidFrame：构造者必须显式给出有效判定，不默认可信。
    #[default]
    InvalidFrame,
}

impl Decision {
    /// 是否达到「可执行危险动作」的门槛。
    pub fn is_confirmed(self) -> bool {
        matches!(self, Self::Confirmed)
    }
}

/// A single detection result from image recognition.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Detection {
    pub item_kind: ItemKind,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub confidence: f32,
    pub buy_x: Option<u32>,
    pub buy_y: Option<u32>,
    /// 该候选的判定等级（Confirmed 才允许点击）。
    pub decision: Decision,
    /// 支撑/反对这个判定的证据。
    pub evidences: Vec<Evidence>,
}

impl Detection {
    /// Create a new detection result.
    pub fn new(
        item_kind: ItemKind,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        confidence: f32,
    ) -> Self {
        Self {
            item_kind,
            x,
            y,
            width,
            height,
            confidence,
            buy_x: None,
            buy_y: None,
            // 默认 Unknown：构造者必须显式给出判定，不默认可执行。
            decision: Decision::Unknown,
            evidences: Vec::new(),
        }
    }

    /// Set the buy button coordinates for this detection.
    pub fn with_buy_position(mut self, buy_x: u32, buy_y: u32) -> Self {
        self.buy_x = Some(buy_x);
        self.buy_y = Some(buy_y);
        self
    }

    /// 设置判定等级与证据。
    pub fn with_decision(mut self, decision: Decision, evidences: Vec<Evidence>) -> Self {
        self.decision = decision;
        self.evidences = evidences;
        self
    }

    /// Buy button coordinates, or `None` when the row has no bound button.
    pub fn buy_point(&self) -> Option<(u32, u32)> {
        match (self.buy_x, self.buy_y) {
            (Some(x), Some(y)) => Some((x, y)),
            _ => None,
        }
    }

    /// `(x, y, width, height)` bounding box.
    pub fn bbox(&self) -> (u32, u32, u32, u32) {
        (self.x, self.y, self.width, self.height)
    }
}
