import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { BobPanel } from "./BobPanel";
import type { BobPresetTemplate, BobStatus } from "../types";

afterEach(cleanup);

const STATUS: BobStatus = {
  available: true,
  bundled: true,
  binary_path: "/app/bob",
  version: "bob 1.1.1",
  devices: ["metal Apple M4 Pro"],
  supports_gpu: true,
  install_hint: "",
};

const PRESETS: BobPresetTemplate[] = [
  {
    id: "walnut_coffee_table",
    name: "现代胡桃木圆角茶几",
    category: "客厅家具",
    description: "圆角茶几",
    default_material: "walnut",
    script: 't = box(1.2, 0.6, 0.4) | mat("walnut")',
  },
  {
    id: "brass_floor_lamp",
    name: "极简黄铜落地灯",
    category: "室内灯具",
    description: "落地灯",
    default_material: "brass",
    script: 'l = cyl(0.15, 1.6) | mat("brass")',
  },
];

describe("BobPanel", () => {
  it("hides .pipe script editor by default and drops furniture at floor drop point", async () => {
    const onPlace = vi.fn().mockResolvedValue(undefined);
    const onStatus = vi.fn();

    render(
      <BobPanel
        status={STATUS}
        presets={PRESETS}
        placedModels={[]}
        selectedModelId={null}
        useGpu={true}
        getDropPointCad={() => [1.5, -0.8]}
        onSelectModel={vi.fn()}
        onPlaceGlbModel={onPlace}
        onUpdatePlacedTransform={vi.fn()}
        onRemovePlacedModel={vi.fn()}
        onFocusCadPoint={vi.fn()}
        onOpenLightbox={vi.fn()}
        onStatusMsg={onStatus}
      />
    );

    // Code editor hidden by default (progressive disclosure)
    expect(screen.queryByText("运行脚本并放入房间")).not.toBeInTheDocument();

    // Clicking "+ 放入房间" evaluates and drops at [1.5, -0.8, 0]
    const dropBtns = screen.getAllByText("+ 放入房间");
    fireEvent.click(dropBtns[0]);

    await waitFor(() => {
      expect(onPlace).toHaveBeenCalledTimes(1);
    });
    const placedArg = onPlace.mock.calls[0][0];
    expect(placedArg.name).toBe("现代胡桃木圆角茶几");
    expect(placedArg.position_cad).toEqual([1.5, -0.8, 0]);

    // Expanding code editor reveals custom runner
    fireEvent.click(screen.getByText("自定义 .pipe 参数建模"));
    expect(screen.getByText("运行脚本并放入房间")).toBeInTheDocument();
  });
});
