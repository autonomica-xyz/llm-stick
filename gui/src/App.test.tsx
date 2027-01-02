import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import App from "./App";

describe("llm-stick wizard", () => {
  it("walks hardware, wifi, usb selection, and a dry-run make", async () => {
    const user = userEvent.setup();
    render(<App />);

    expect(screen.getByRole("heading", { name: "llm-stick" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: /16 GB laptop/i }));
    await user.click(screen.getByRole("button", { name: "Continue" }));

    await user.click(screen.getByLabelText("Configure Wi-Fi"));
    await user.type(screen.getByLabelText("Network name (SSID)"), "Studio");
    await user.type(screen.getByLabelText("Password"), "correcthorse");
    expect(screen.getByLabelText("Password")).toHaveAttribute("type", "password");
    await user.click(screen.getByRole("button", { name: "Show" }));
    expect(screen.getByLabelText("Password")).toHaveAttribute("type", "text");
    await user.type(screen.getByLabelText("Search country"), "Slov");
    await user.click(screen.getByRole("option", { name: /SI · Slovenia/i }));
    expect(screen.getByText(/Selected:/)).toHaveTextContent("SI");
    await user.click(screen.getByLabelText("Remember Wi-Fi networks joined on the stick"));
    await user.click(screen.getByRole("button", { name: "Continue" }));

    expect(await screen.findByText(/Kingston DataTraveler 70/)).toBeInTheDocument();
    expect(screen.getByText(/too small for this profile/)).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: /Kingston DataTraveler 70/ }));
    await user.click(screen.getByRole("button", { name: "Continue" }));

    expect(screen.getByText("Saved on the stick")).toBeInTheDocument();
    await user.type(screen.getByPlaceholderText("sim-kingston"), "sim-kingston");
    await user.click(screen.getByRole("button", { name: "Run dry make" }));
    expect(await screen.findByText(/Dry run finished/)).toBeInTheDocument();
    expect(screen.getByText(/Logs appear here|dry-run|simulation complete/)).toBeTruthy();
    const logs = document.querySelector(".logs")?.textContent ?? "";
    expect(logs).not.toContain("correcthorse");
  });
});
