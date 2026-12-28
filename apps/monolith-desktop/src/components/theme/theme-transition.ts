import { flushSync } from "react-dom";

/**
 * View Transitions API 最小类型（TS DOM lib 可能尚未内置）
 */
type DocumentWithViewTransition = Document & {
  startViewTransition?: (callback: () => void) => {
    ready: Promise<void>;
    finished: Promise<void>;
  };
};

/** 动画展开原点（视口坐标，通常是点击位置） */
export interface TransitionOrigin {
  x: number;
  y: number;
}

/**
 * 带过渡动画的主题切换（View Transitions API + clip-path 圆形展开）
 *
 * - 切到亮色：新（亮）视图从原点圆形展开覆盖全屏
 * - 切到暗色：旧（亮）视图圆形收缩消失，露出下方的暗色视图
 * - 浏览器不支持 startViewTransition 或用户偏好减弱动效时直接切换
 *
 * 配套的 ::view-transition-*(root) 规则定义在 index.css。
 *
 * @param toDark 切换后是否为暗色（决定动画方向与目标图层）
 * @param apply  实际执行主题切换的回调（内部需用 flushSync 同步冲刷 DOM）
 * @param origin 展开原点（视口坐标），默认视口中心
 */
export function applyThemeWithTransition(
  toDark: boolean,
  apply: () => void,
  origin?: TransitionOrigin,
) {
  const doc = document as DocumentWithViewTransition;
  const canTransition =
    typeof doc.startViewTransition === "function" &&
    !window.matchMedia("(prefers-reduced-motion: reduce)").matches;

  if (!canTransition) {
    apply();
    return;
  }

  // 标记主题切换过渡进行中：index.css 用 html.theme-transition 取消
  // 页面级 view-transition-name 分组并抑制根淡入淡出，保证整页只做 wipe
  const root = document.documentElement;
  root.classList.add("theme-transition");

  // 主题切换必须在 startViewTransition 回调内同步完成，否则快照抓不到新状态
  const transition = doc.startViewTransition!(() => {
    flushSync(apply);
  });

  transition.finished.finally(() => {
    root.classList.remove("theme-transition");
  });

  // 展开原点：优先点击位置，否则用视口中心
  const x = origin?.x ?? innerWidth / 2;
  const y = origin?.y ?? innerHeight / 2;
  // 终点半径：原点到最远视口角的距离，保证圆能完全盖住视口
  const endRadius = Math.hypot(
    Math.max(x, innerWidth - x),
    Math.max(y, innerHeight - y),
  );
  // clip-path 圆的百分比半径以 sqrt(w^2+h^2)/sqrt(2) 为参考基准
  const ratioX = (100 * x) / innerWidth;
  const ratioY = (100 * y) / innerHeight;
  const referR = Math.hypot(innerWidth, innerHeight) / Math.SQRT2;
  const ratioR = (100 * endRadius) / referR;

  transition.ready.then(() => {
    const clipPath = [
      `circle(0% at ${ratioX}% ${ratioY}%)`,
      `circle(${ratioR}% at ${ratioX}% ${ratioY}%)`,
    ];
    document.documentElement.animate(
      {
        clipPath: toDark ? [...clipPath].reverse() : clipPath,
      },
      {
        duration: 400,
        easing: "ease-in",
        fill: "both",
        // 切暗色：收缩旧视图（亮在上）；切亮色：展开新视图（亮在上）
        pseudoElement: toDark
          ? "::view-transition-old(root)"
          : "::view-transition-new(root)",
      },
    );
  });
}