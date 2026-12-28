/** @type {import('tailwindcss').Config} */
export default {
  content: ["./index.html", "./src/**/*.{js,ts,jsx,tsx}"],
  darkMode: "class",
  theme: {
    extend: {
      colors: {
        // ═══ shadcn 语义层（组件库依赖，勿删）═══
        background: "var(--background)",
        foreground: "var(--foreground)",
        card: {
          DEFAULT: "var(--card)",
          foreground: "var(--card-foreground)",
        },
        popover: {
          DEFAULT: "var(--popover)",
          foreground: "var(--popover-foreground)",
        },
        // 品牌主色（由 html[data-accent] 控制 5 种强调色）
        primary: {
          DEFAULT: "var(--primary)",
          foreground: "var(--primary-foreground)",
          hover: "var(--primary-hover)",
          soft: "var(--primary-soft)",
        },
        secondary: {
          DEFAULT: "var(--secondary)",
          foreground: "var(--secondary-foreground)",
        },
        // hover/选中背景（shadcn 语义：浅色填充，非品牌色）
        accent: {
          DEFAULT: "var(--accent)",
          foreground: "var(--accent-foreground)",
        },
        muted: {
          DEFAULT: "var(--muted)",
          foreground: "var(--muted-foreground)",
        },
        destructive: {
          DEFAULT: "var(--destructive)",
          foreground: "var(--destructive-foreground)",
        },
        // 表面层级
        surface: {
          DEFAULT: "var(--surface)",
          muted: "var(--surface-muted)",
          hover: "var(--surface-hover)",
        },
        // 边框层级
        line: {
          DEFAULT: "var(--line)",
          strong: "var(--line-strong)",
        },
        // 文字层级
        ink: {
          DEFAULT: "var(--ink)",
          muted: "var(--ink-muted)",
          subtle: "var(--ink-subtle)",
        },
        // 品牌金（固定，不随 accent 切换）
        brand: {
          DEFAULT: "var(--brand)",
          strong: "var(--brand-strong)",
        },
        border: {
          DEFAULT: "var(--border)",
          subtle: "var(--border)",
          strong: "var(--border-strong)",
        },
        input: "var(--input)",
        ring: "var(--ring)",
        // 侧栏（shadcn 标准）
        sidebar: {
          DEFAULT: "var(--sidebar)",
          foreground: "var(--sidebar-foreground)",
          primary: "var(--sidebar-primary)",
          "primary-foreground": "var(--sidebar-primary-foreground)",
          accent: "var(--sidebar-accent)",
          "accent-foreground": "var(--sidebar-accent-foreground)",
          border: "var(--sidebar-border)",
          ring: "var(--sidebar-ring)",
        },
        // ═══ Monolith 兼容旧组件命名（bg-bg-* / text-text-*）═══
        bg: {
          primary: "var(--background)",
          secondary: "var(--surface)",
          tertiary: "var(--surface-muted)",
          hover: "var(--surface-hover)",
        },
        text: {
          primary: "var(--foreground)",
          secondary: "var(--ink-muted)",
          muted: "var(--muted-foreground)",
        },
        status: {
          running: "#3b82f6",
          success: "#30a46c",
          waiting: "#d97706",
          failed: "#e5484d",
          cancelled: "#73737a",
        },
      },
      fontFamily: {
        sans: ['"Satoshi"', '"PingFang SC"', '"Microsoft YaHei"', "system-ui", "sans-serif"],
        mono: ["JetBrains Mono", "Menlo", "monospace"],
        brand: ['"Bahamas Bold"', '"Satoshi"', "sans-serif"],
      },
      fontSize: {
        // 全局字号梳理：xs 由 11px 提至 12px（次级说明/值），行高维持 16px
        xs: ["12px", "16px"],
        sm: ["13px", "20px"],
        base: ["14px", "22px"],
        lg: ["16px", "24px"],
      },
      spacing: {
        0.5: "2px",
        1: "4px",
        2: "8px",
        3: "12px",
        4: "16px",
        6: "24px",
        8: "32px",
      },
      borderRadius: {
        sm: "4px",
        md: "6px",
        lg: "8px",
        xl: "10px",
        "2xl": "12px",
        mail: "7px",
        "mail-lg": "9px",
        "mail-xl": "13px",
      },
      boxShadow: {
        mail: "0 1px 2px rgba(15,15,20,.04), 0 8px 32px rgba(15,15,20,.04)",
        "mail-lg": "0 1px 2px rgba(0,0,0,.2), 0 12px 40px rgba(0,0,0,.18)",
        "mail-pop": "0 18px 48px rgba(0,0,0,.18)",
        xs: "0 1px 2px 0 rgb(0 0 0 / 0.05)",
      },
      transitionTimingFunction: {
        mail: "cubic-bezier(.22,.72,.22,1)",
      },
    },
  },
  plugins: [require("tailwindcss-animate")],
};
