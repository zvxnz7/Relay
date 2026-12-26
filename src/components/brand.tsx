import { cn } from "cn";

/**
 * Relay brand mark: two connected nodes on the primary-colour tile.
 * Used in the sidebar and as the favicon (public/relay.svg).
 */
export function Brand({ className }: { className?: string }) {
  return (
    <svg
      viewBox="0 0 32 32"
      fill="none"
      className={cn("size-6 shrink-0", className)}
      role="img"
      aria-label="Relay logo"
    >
      <rect width="32" height="32" rx="8" className="fill-primary" />
      <path
        d="M13.9 18.1 18.1 13.9"
        stroke="var(--color-primary-foreground)"
        strokeWidth="2.4"
        strokeLinecap="round"
      />
      <circle
        cx="11.5"
        cy="20.5"
        r="3.25"
        className="fill-primary-foreground"
      />
      <circle
        cx="20.5"
        cy="11.5"
        r="3.25"
        className="fill-primary-foreground"
        fillOpacity="0.55"
      />
    </svg>
  );
}
