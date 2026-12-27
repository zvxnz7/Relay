import { useRef } from "react";
import { Button } from "@/components/ui/button";
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogTitle,
  AlertDialogTrigger,
} from "@/components/ui/alert-dialog";
import { useLocale } from "@/hooks/use-locale";

interface ConfirmActionProps {
  trigger: string;
  title: string;
  description: string;
  confirm: string;
  subject?: string;
  disabled?: boolean;
  onConfirm: () => void;
}

/** Confirm a destructive action with a focus-trapped, keyboard-dismissible dialog. */
export function ConfirmAction({
  trigger,
  title,
  description,
  confirm,
  subject,
  disabled,
  onConfirm,
}: ConfirmActionProps) {
  const { t } = useLocale();
  const triggerRef = useRef<HTMLButtonElement>(null);
  return (
    <AlertDialog>
      <AlertDialogTrigger asChild>
        <Button
          ref={triggerRef}
          size="sm"
          variant="outline"
          disabled={disabled}
        >
          {t(trigger)}
        </Button>
      </AlertDialogTrigger>
      <AlertDialogContent
        onCloseAutoFocus={(event) => {
          if (!triggerRef.current?.isConnected) {
            event.preventDefault();
            document.getElementById("main-content")?.focus();
          }
        }}
      >
        <AlertDialogTitle>{t(title)}</AlertDialogTitle>
        <AlertDialogDescription>
          {subject && (
            <span className="mb-1 block font-medium text-foreground">
              {subject}
            </span>
          )}
          {t(description)}
        </AlertDialogDescription>
        <div className="flex flex-wrap justify-end gap-2">
          <AlertDialogCancel asChild>
            <Button variant="outline">{t("Cancel")}</Button>
          </AlertDialogCancel>
          <AlertDialogAction asChild>
            <Button variant="destructive" onClick={onConfirm}>
              {t(confirm)}
            </Button>
          </AlertDialogAction>
        </div>
      </AlertDialogContent>
    </AlertDialog>
  );
}
