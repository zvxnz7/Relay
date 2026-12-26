import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { Radar } from "lucide-react";
import { EmptyState } from "@/components/empty-state";

describe("EmptyState", () => {
  it("renders title, description and optional action", () => {
    render(
      <EmptyState
        icon={Radar}
        title="No devices paired"
        description="Nothing here yet."
        action={<button type="button">Scan network</button>}
      />,
    );

    expect(
      screen.getByRole("heading", { name: "No devices paired" }),
    ).toBeInTheDocument();
    expect(screen.getByText("Nothing here yet.")).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Scan network" }),
    ).toBeInTheDocument();
  });
});
