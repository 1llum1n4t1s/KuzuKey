import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";

export type Option = { value: string; label: string };

export const knownValue = (options: Option[], value: string, fallback: string) =>
    options.some((option) => option.value === value) ? value : fallback;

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
