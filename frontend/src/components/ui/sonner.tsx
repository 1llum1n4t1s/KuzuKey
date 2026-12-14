import { useTheme } from "@/components/theme-provider"
import { Toaster as Sonner, ToasterProps } from "sonner"

const Toaster = ({ ...props }: ToasterProps) => {
  const { resolved } = useTheme()

  return (
    <Sonner
      theme={resolved}
      className="toaster group"
      style={
        {
          "--normal-bg": "var(--popover)",
          "--normal-text": "var(--popover-foreground)",
          "--normal-border": "var(--border)",
        } as React.CSSProperties
      }
      // 通知の中のボタンは、画面の副ボタン（Button の secondary・sm）の見た目にそろえる。
      // sonner の既定の指定より優先させるので ! を付ける
      toastOptions={{
        classNames: {
          actionButton:
            "h-8! rounded-md! px-3! text-sm! font-medium! bg-secondary! text-secondary-foreground!",
        },
      }}
      {...props}
    />
  )
}

export { Toaster }
