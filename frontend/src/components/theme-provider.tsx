import { createContext, useContext, useEffect, useLayoutEffect, useState } from "react"
import { invoke } from "@tauri-apps/api/core"

// 配色の一覧（crates/shared の THEMES と同じ名前）。候補ウィンドウと同じ設定（`appearance.theme`）を使う。
// scheme は明暗で、自動は Windows の設定に合わせる。暗い配色を足すときは index.html にも書く
export const THEMES = [
  { value: "auto", label: "自動（Windows の設定）", scheme: null },
  { value: "light", label: "ライト", scheme: "light" },
  { value: "dark", label: "ダーク", scheme: "dark" },
  { value: "onedark", label: "OneDark", scheme: "dark" },
  { value: "pastel-pink", label: "パステルピンク", scheme: "light" },
  { value: "pastel-blue", label: "パステルブルー", scheme: "light" },
  { value: "pastel-aurora", label: "パステルオーロラ", scheme: "light" },
  { value: "xp", label: "WindowsXP 風", scheme: "light" },
] as const

export type Theme = (typeof THEMES)[number]["value"]

const STORAGE_KEY = "kuzukey-theme"

type ThemeProviderState = {
  theme: Theme
  resolved: "light" | "dark"
  setTheme: (theme: Theme) => void
}

const ThemeProviderContext = createContext<ThemeProviderState>({
  theme: "auto",
  resolved: "light",
  setTheme: () => null,
})

export const isTheme = (value: unknown): value is Theme =>
  THEMES.some((theme) => theme.value === value)

const systemQuery = () => window.matchMedia("(prefers-color-scheme: dark)")

export function ThemeProvider({ children }: { children: React.ReactNode }) {
  // 起動直後のちらつきを避けるため、前回の値を先に使い、設定ファイルの値で上書きする
  const [theme, setThemeState] = useState<Theme>(() => {
    const cached = localStorage.getItem(STORAGE_KEY)
    return isTheme(cached) ? cached : "auto"
  })
  const [systemDark, setSystemDark] = useState(() => systemQuery().matches)

  useEffect(() => {
    invoke<{ appearance?: { theme?: string } }>("get_config")
      .then((config) => {
        const saved = config.appearance?.theme
        if (isTheme(saved)) {
          localStorage.setItem(STORAGE_KEY, saved)
          setThemeState(saved)
        }
      })
      .catch(() => {})
  }, [])

  useEffect(() => {
    const query = systemQuery()
    const onChange = () => setSystemDark(query.matches)
    query.addEventListener("change", onChange)
    return () => query.removeEventListener("change", onChange)
  }, [])

  const resolved = THEMES.find((item) => item.value === theme)?.scheme ?? (systemDark ? "dark" : "light")

  useLayoutEffect(() => {
    document.documentElement.classList.toggle("dark", resolved === "dark")
    document.documentElement.dataset.theme = theme
    // タイトルバーを窓の背景色に合わせる（Rust 側。ブラウザーで開いたときは何もしない）
    invoke("set_window_theme", { mode: theme, resolved }).catch(() => {})
  }, [theme, resolved])

  const value: ThemeProviderState = {
    theme,
    resolved,
    setTheme: (next: Theme) => {
      localStorage.setItem(STORAGE_KEY, next)
      setThemeState(next)
    },
  }

  return (
    <ThemeProviderContext value={value}>
      {children}
    </ThemeProviderContext>
  )
}

export const useTheme = () => useContext(ThemeProviderContext)
