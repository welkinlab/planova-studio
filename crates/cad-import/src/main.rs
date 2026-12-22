use std::path::PathBuf;

use anyhow::{Context, Result};
use cad_import::{import_dxf_interior_with_options, list_dxf_sheets, ImportOptions};

fn parse_roi_arg(s: &str) -> Result<[f64; 4]> {
    let parts: Vec<f64> = s
        .split(',')
        .map(|p| p.trim().parse::<f64>())
        .collect::<std::result::Result<Vec<_>, _>>()
        .with_context(|| format!("--roi 格式应为 x0,y0,x1,y1（单位米），收到: {s}"))?;
    anyhow::ensure!(
        parts.len() == 4,
        "--roi 需要 4 个坐标值 x0,y0,x1,y1，收到 {} 个",
        parts.len()
    );
    Ok([parts[0], parts[1], parts[2], parts[3]])
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        eprintln!(
            "用法: cad-inspect <dxf文件路径> [--list-sheets] [--sheet <索引>] [--roi x0,y0,x1,y1] [--bench] [--out <json输出路径>]"
        );
        std::process::exit(1);
    }
    let path = PathBuf::from(&args[1]);
    let list_only = args.iter().any(|a| a == "--list-sheets");
    let show_bench = args.iter().any(|a| a == "--bench");
    let out_json = args
        .windows(2)
        .find(|w| w[0] == "--out")
        .map(|w| PathBuf::from(&w[1]));
    let sheet_index = args
        .windows(2)
        .find(|w| w[0] == "--sheet")
        .and_then(|w| w[1].parse::<usize>().ok());
    let roi = args
        .windows(2)
        .find(|w| w[0] == "--roi")
        .map(|w| parse_roi_arg(&w[1]))
        .transpose()?;

    if list_only {
        let sheets = list_dxf_sheets(&path)?;
        println!("=== 检测到 {} 个候选子图框 ===", sheets.len());
        for s in &sheets {
            println!(
                "  #{} | {:.1}m × {:.1}m | score={:.0} | ents={} inserts={} room_texts={} | bbox=[{:.2},{:.2},{:.2},{:.2}] | labels={:?}",
                s.index,
                s.width_m,
                s.height_m,
                s.score,
                s.entity_count,
                s.insert_count,
                s.room_text_count,
                s.bbox_m[0],
                s.bbox_m[1],
                s.bbox_m[2],
                s.bbox_m[3],
                s.sample_labels
            );
        }
        return Ok(());
    }

    let opts = ImportOptions { roi, sheet_index };
    let res = import_dxf_interior_with_options(&path, &opts)?;
    let r = &res.report;
    let t = &res.timing;

    println!("=== T3 DXF 室内诊断报告 ===");
    println!("文件: {}", r.source_file);
    println!(
        "版本: {} | 编码: {} | 单位换算: {} m/unit | 候选子图: {} 个",
        r.acad_version.as_deref().unwrap_or("unknown"),
        r.detected_encoding,
        r.unit_scale_to_meters,
        res.sheets.len()
    );
    println!(
        "户型居中范围: {:.2}m × {:.2}m",
        r.apartment_bbox_m[2] - r.apartment_bbox_m[0],
        r.apartment_bbox_m[3] - r.apartment_bbox_m[1]
    );
    println!(
        "识别汇总: 墙体 {} 段 | 门窗 {} 个 | 家具代理 {} 个",
        r.wall_count, r.opening_count, r.furniture_count
    );
    println!(
        "耗时统计: 总计 {:.1}ms (parse {:.1}ms | sheets {:.1}ms | flatten {:.1}ms | open/furn {:.1}ms | walls {:.1}ms) | 过滤噪声={} 跳过非实心填充={} 剪枝框外块={}",
        t.total_ms,
        t.parse_ms,
        t.sheet_discover_ms,
        t.flatten_ms,
        t.openings_furn_ms,
        t.wall_extract_ms,
        t.skipped_noise_entities,
        t.skipped_non_solid_hatches,
        t.pruned_out_of_roi_inserts
    );

    if show_bench {
        return Ok(());
    }

    println!("\n--- 图层自动归类（按有效线段数排序）---");
    for l in &r.layers {
        if l.segment_count == 0 && l.insert_count == 0 {
            continue;
        }
        println!(
            "  {:<24} | {:<10} | segs:{:4} | inserts:{:3} | texts:{:2}",
            l.name,
            format!("{:?}", l.suggested_role),
            l.segment_count,
            l.insert_count,
            l.text_count
        );
    }

    println!("\n--- 识别到的建筑构造（按构造类型明细）---");
    for w in &res.document.walls {
        println!(
            "  {} [{:<16}] z={:.2}..{:.2}m | thick={:.2}m | ({:.2},{:.2})->({:.2},{:.2}) | layer={}",
            w.id,
            format!("{:?}", w.role),
            w.base_z_m,
            w.base_z_m + w.height_m,
            w.thickness_m,
            w.start.x,
            w.start.y,
            w.end.x,
            w.end.y,
            w.layer
        );
    }

    println!("\n--- 识别到的门窗（前 15 个）---");
    for o in res.document.openings.iter().take(15) {
        println!(
            "  {} [{:?}] {:.2}m × {:.2}m (高 {:.2}m, 窗台 {:.2}m) @ ({:.2}, {:.2}) [{}]",
            o.id, o.kind, o.width_m, o.depth_m, o.height_m, o.sill_height_m, o.center.x, o.center.y, o.layer
        );
    }

    println!("\n--- 识别到的家具体块（前 25 个）---");
    for f in res.document.furniture.iter().take(25) {
        println!(
            "  {} [{:?}] {:.2}×{:.2}×{:.2}m | yaw={:.0}° @ ({:.2}, {:.2}) block={}",
            f.id,
            f.kind,
            f.size_m[0],
            f.size_m[1],
            f.size_m[2],
            f.yaw_deg,
            f.center.x,
            f.center.y,
            f.source_block.as_deref().unwrap_or("-")
        );
    }

    if !r.warnings.is_empty() {
        println!("\n--- 提示与建议 ---");
        for w in &r.warnings {
            println!("  ! {}", w);
        }
    }

    if let Some(out) = out_json {
        let payload = serde_json::json!({
            "report": res.report,
            "document": res.document,
            "sheets": res.sheets,
            "timing": res.timing,
        });
        std::fs::write(&out, serde_json::to_string_pretty(&payload)?)
            .with_context(|| format!("写入 JSON 失败: {}", out.display()))?;
        println!("\n已导出完整 JSON: {}", out.display());
    }

    Ok(())
}
