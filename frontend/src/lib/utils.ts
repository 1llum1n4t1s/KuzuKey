export { cn } from "tailwind-variants"

/** 押した操作が画面から消えて、次に使う場所が決まらないときに、本文へフォーカスを移す。 */
export const focusMain = () => document.querySelector<HTMLElement>("main")?.focus()
