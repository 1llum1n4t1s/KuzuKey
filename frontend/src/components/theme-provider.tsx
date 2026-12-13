import { createContext, useContext, useEffect, useLayoutEffect, useState } from "react"
import { invoke } from "@tauri-apps/api/core"

// 自動（Windows の設定に合わせる）・ライト・ダーク。候補ウィンドウと同じ設定（`appearance.theme`）を使う
export type Theme = "auto" | "light" | "dark"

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

const isTheme = (value: unknown): value is Theme =>
  value === "auto" || value === "light" || value === "dark"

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

  const resolved = theme === "auto" ? (systemDark ? "dark" : "light") : theme

  useLayoutEffect(() => {
    document.documentElement.classList.toggle("dark", resolved === "dark")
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
    <ThemeProviderContext.Provider value={value}>
      {children}
    </ThemeProviderContext.Provider>
  )
}

export const useTheme = () => useContext(ThemeProviderContext)
