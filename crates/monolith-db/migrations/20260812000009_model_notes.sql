-- U4 模型「备注」字段（对齐 cursor-byok 的 tooltipData，hover 展示）
--
-- 纯加列，可回滚（回滚 = 忽略该列）；NULL 表示未填写备注。

ALTER TABLE models ADD COLUMN notes TEXT;
