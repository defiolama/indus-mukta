// MosaicSpinner — 8 点马赛克旋转圈，侧栏会话状态与时间线「生成中」状态行共用的记号；
// 颜色跟随 currentColor，旋转动画与填色由 index.css 的 .mosaic-spinner 规则提供。

// 透明度从头到尾递减，步进旋转时形成拖尾
const DOT_OPACITIES = [1, 0.85, 0.7, 0.55, 0.4, 0.3, 0.22, 0.15];

export function MosaicSpinner({ size = 12, className }: { size?: number; className?: string }) {
  return (
    <svg
      className={className ? `mosaic-spinner ${className}` : "mosaic-spinner"}
      width={size}
      height={size}
      viewBox="0 0 12 12"
      aria-hidden="true"
    >
      {DOT_OPACITIES.map((opacity, index) => (
        <circle
          key={index}
          cx="6"
          cy="1.9"
          r="1.1"
          opacity={opacity}
          transform={`rotate(${index * 45} 6 6)`}
        />
      ))}
    </svg>
  );
}
