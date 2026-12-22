import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { RenderPanel } from "./RenderPanel";
import type { BobStatus } from "../types";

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

describe("RenderPanel", () => {
  it("switches render styles, qualities, and triggers local ray-trace render", () => {
    const onChangeStyle = vi.fn();
    const onChangeQuality = vi.fn();
    const onRunBob = vi.fn();
    const onChangeMode = vi.fn();

    render(
      <RenderPanel
        bobStatus={STATUS}
        renderMode="bob"
        onChangeRenderMode={onChangeMode}
        useGpu={true}
        onChangeUseGpu={vi.fn()}
        renderingBob={false}
        bobStyle="interior_daylight"
        onChangeBobStyle={onChangeStyle}
        bobQuality="fast"
        onChangeBobQuality={onChangeQuality}
        bobRender={null}
        renderHistory={[]}
        onSelectHistoryRender={vi.fn()}
        onRunBobRender={onRunBob}
        roomName="客厅"
        onChangeRoomName={vi.fn()}
        stylePreset="奶油原木风"
        stylePresets={["奶油原木风"]}
        onChangeStylePreset={vi.fn()}
        userPrompt="自然光"
        onChangeUserPrompt={vi.fn()}
        exportingPasses={false}
        passes={[]}
        savedDir={null}
        onExportPasses={vi.fn()}
        onOpenLightbox={vi.fn()}
      />
    );

    fireEvent.click(screen.getByText("暖调黄昏"));
    expect(onChangeStyle).toHaveBeenCalledWith("warm_evening");

    fireEvent.click(screen.getByText("高清精渲"));
    expect(onChangeQuality).toHaveBeenCalledWith("high");

    fireEvent.click(screen.getByText("按当前视角光追出图"));
    expect(onRunBob).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByText("AI 参照图"));
    expect(onChangeMode).toHaveBeenCalledWith("ai");
  });
});
