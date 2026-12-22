import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { CommandPalette, type CommandItem } from "./CommandPalette";

afterEach(cleanup);

describe("CommandPalette", () => {
  const makeItems = (): CommandItem[] => [
    { id: "wall", group: "工具", label: "画墙", keywords: "wall", shortcut: "W", action: vi.fn() },
    { id: "measure", group: "工具", label: "3D 尺子测距", keywords: "ruler", shortcut: "M", action: vi.fn() },
    { id: "render", group: "出图", label: "Bob 本地光追出图", keywords: "raytrace", action: vi.fn() },
  ];

  it("renders nothing when closed", () => {
    const { container } = render(
      <CommandPalette open={false} items={makeItems()} onClose={vi.fn()} />
    );
    expect(container.firstChild).toBeNull();
  });

  it("filters by Chinese label or English keyword and executes via keyboard", () => {
    const items = makeItems();
    const onClose = vi.fn();
    render(<CommandPalette open={true} items={items} onClose={onClose} />);

    const input = screen.getByPlaceholderText("搜索命令、视角、工具或摆件...");
    fireEvent.change(input, { target: { value: "raytrace" } });
    expect(screen.getByText("Bob 本地光追出图")).toBeInTheDocument();
    expect(screen.queryByText("画墙")).not.toBeInTheDocument();

    fireEvent.keyDown(input, { key: "Enter" });
    expect(items[2].action).toHaveBeenCalledTimes(1);
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("closes on Escape key", () => {
    const onClose = vi.fn();
    render(<CommandPalette open={true} items={makeItems()} onClose={onClose} />);
    const input = screen.getByPlaceholderText("搜索命令、视角、工具或摆件...");
    fireEvent.keyDown(input, { key: "Escape" });
    expect(onClose).toHaveBeenCalledTimes(1);
  });
});
