import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";

export type Option = { value: string; label: string };

/** 値と表示名の一覧から 1 つ選ぶ。残りの属性（名前・幅など）は、開くボタンに渡る。 */
export function OptionSelect({
    value,
    onValueChange,
    options,
    contentClassName,
    ...trigger
}: Omit<React.ComponentProps<typeof SelectTrigger>, "value" | "children"> & {
    value: string;
    onValueChange: (value: string) => void;
    options: Option[];
    contentClassName?: string;
}) {
    return (
        <Select value={value} onValueChange={onValueChange}>
            <SelectTrigger {...trigger}>
                <SelectValue />
            </SelectTrigger>
            <SelectContent className={contentClassName}>
                {options.map((option) => (
                    <SelectItem key={option.value} value={option.value}>
                        {option.label}
                    </SelectItem>
                ))}
            </SelectContent>
        </Select>
    );
}
