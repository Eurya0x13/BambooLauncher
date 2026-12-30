// Copyright 2026 mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
//! ChartPage.kt examples using the launcher's public chart controls.
use super::*;
use bamboo_design::design_system::{
    chart::{
        BarArrangement, BarChart, ChartBehavior, ChartPoint, ChartSeries, Gauge, LineChart,
        LinearGauge, chart_color, format_value,
    },
    content::text::formatted_counter,
};
use bamboo_ui_widgets::storage::StorageChart;

const DAYS: [&str; 7] = ["周一", "周二", "周三", "周四", "周五", "周六", "周日"];
const WEEK: [u32; 7] = [7420, 9180, 6850, 11280, 8340, 13160, 9650];
const MONTH: [u32; 30] = [
    6820, 8410, 7930, 10520, 9140, 12480, 8760, 6390, 7580, 9420, 8150, 11060, 13240, 9870, 7120,
    8640, 6950, 9530, 10280, 12890, 10140, 7460, 8290, 8910, 7680, 11420, 13650, 9320, 8040, 9510,
];
const STORAGE: [(&str, u64); 4] = [("应用", 68), ("照片", 46), ("媒体", 29), ("系统数据", 19)];

pub(super) struct Charts {
    pub visible: bool,
    dataset: usize,
    arrangement: usize,
    inspecting: bool,
    line: [bool; 4],
    battery: Entity<SliderState>,
    focus: FocusHandle,
}

impl Charts {
    pub(super) fn new(cx: &mut Context<Gallery>) -> Self {
        let battery = cx.new(|_| {
            SliderState::new()
                .min(0.)
                .max(100.)
                .step(1.)
                .default_value(72.)
        });
        cx.subscribe(&battery, |_, _, event, cx| {
            if let SliderEvent::Change(_) = event {
                cx.notify();
            }
        })
        .detach();
        Self {
            visible: false,
            dataset: 0,
            arrangement: 0,
            inspecting: false,
            line: [true, true, true, false],
            battery,
            focus: cx.focus_handle(),
        }
    }
}

fn week(name: &'static str, values: [f64; 7]) -> ChartSeries {
    let points = DAYS
        .into_iter()
        .zip(values)
        .map(|(day, value)| ChartPoint::new(day, value))
        .collect();
    ChartSeries::new(name, points)
}

fn dot(index: usize, cx: &App) -> Div {
    div()
        .flex_none()
        .size(ui_length(METRIC_CHART_LEGEND_DOT))
        .bg(chart_color(index, cx))
        .g2(Curve::Pill)
}

fn legend(series: &[ChartSeries], cx: &App) -> Div {
    row()
        .flex_wrap()
        .children(series.iter().enumerate().map(|(i, item)| {
            row().gap(ui_length(SPACE_TIGHT)).child(dot(i, cx)).child(
                TEXT_LABEL.label(div().text_color(palette(cx).text_muted), item.label.clone()),
            )
        }))
}

impl Gallery {
    pub(super) fn bars(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let demo = &self.charts;
        let panel = self
            .section(IconName::Activity, "柱状图", cx)
            .min_w_0()
            .child(segmented(
                "chart-data",
                "统计数据",
                &[(None, "本周步数"), (None, "近 30 天"), (None, "屏幕时间")],
                demo.dataset,
                cx.listener(|view, i: &usize, _, cx| {
                    view.charts.dataset = *i;
                    view.charts.inspecting = false;
                    cx.notify();
                }),
                cx,
            ));
        if demo.dataset == 2 {
            let series = vec![
                week("效率", [2.4, 2.8, 3.1, 2.6, 2.2, 1.1, 1.3]),
                week("社交", [1.2, 1.0, 1.4, 1.1, 1.8, 2.3, 2.0]),
                week("媒体", [0.9, 0.7, 1.1, 0.8, 1.5, 2.6, 2.2]),
            ];
            let mode = [BarArrangement::Stacked, BarArrangement::Grouped][demo.arrangement];
            return panel
                .child(segmented(
                    "chart-arrangement",
                    "柱状图排列",
                    &[(None, "堆叠"), (None, "并排")],
                    demo.arrangement,
                    cx.listener(|view, i: &usize, _, cx| {
                        view.charts.arrangement = *i;
                        cx.notify();
                    }),
                    cx,
                ))
                .child(legend(&series, cx))
                .child(
                    BarChart::new("bars", series)
                        .arrangement(mode)
                        .value_formatter(|v| format!("{} 小时", format_value(v))),
                );
        }

        let steps: &[u32] = if demo.dataset == 0 { &WEEK } else { &MONTH };
        let avg = steps.iter().sum::<u32>() as f64 / steps.len() as f64;
        let points = steps
            .iter()
            .enumerate()
            .map(|(i, &n)| {
                if demo.dataset == 0 {
                    ChartPoint::new(DAYS[i], n.into())
                } else {
                    ChartPoint::new(format!("{}日", i + 1), n.into())
                }
            })
            .collect();
        let hidden = selection_amount("chart-summary".into(), demo.inspecting, window, cx);
        let owner = cx.weak_entity();
        panel
            .child(
                row()
                    .opacity(1. - hidden)
                    .gap(ui_length(SPACE_S2))
                    .child(muted("日均", cx))
                    .child(TEXT_H1.apply(div().child(formatted_counter(
                        "mean",
                        avg.round() as i64,
                        format_value(avg.round()),
                    ))))
                    .child(muted("步", cx)),
            )
            .child(
                BarChart::new("bars", vec![ChartSeries::new("步数", points)])
                    .behavior(ChartBehavior {
                        annotation_above_chart: true,
                        ..Default::default()
                    })
                    .on_selection_change(move |selected, _, cx| {
                        let _ = owner.update(cx, |view, cx| {
                            view.charts.inspecting = selected.is_some();
                            cx.notify();
                        });
                    })
                    .axis_formatter(format_value)
                    .value_formatter(|v| format!("{} 步", format_value(v))),
            )
            .child(TEXT_CAPTION.apply(muted("按住柱子左右滑动，查看单日步数。", cx)))
    }

    pub(super) fn temperatures(&self, cx: &Context<Self>) -> Div {
        let [smooth, area, compare, points] = self.charts.line;
        let mut series = vec![week("最高温", [21., 23., 19., 22., 26., 25., 22.])];
        if compare {
            series.push(week("最低温", [13., 15., 12., 14., 17., 16., 14.]));
        }
        let options = ["平滑", "填充", "最低温", "圆点"]
            .into_iter()
            .enumerate()
            .map(|(i, label)| {
                feedback::tag(("line-option", i), label, self.charts.line[i]).on_click(cx.listener(
                    move |view, _, _, cx| {
                        view.charts.line[i] = !view.charts.line[i];
                        cx.notify();
                    },
                ))
            });
        self.section(IconName::Monitor, "未来七天气温", cx)
            .min_w_0()
            .child(row().gap(ui_length(SPACE_S2)).flex_wrap().children(options))
            .child(legend(&series, cx))
            .child(
                LineChart::new("temperatures", series)
                    .smooth(smooth)
                    .area(area)
                    .points(points)
                    .value_formatter(|v| format!("{v:.0} °C")),
            )
    }

    pub(super) fn storage(&self, cx: &Context<Self>) -> Div {
        self.section(IconName::HardDrive, "存储空间", cx)
            .min_w_0()
            .child(StorageChart::new(
                "gallery-storage",
                "已用空间",
                "共 256 GB",
                STORAGE.to_vec(),
                |n| format!("{n} GB"),
            ))
    }

    pub(super) fn gauges(&self, cx: &Context<Self>) -> Div {
        let demo = &self.charts;
        let battery = f64::from(demo.battery.read(cx).value().end());
        self.section(IconName::Gauge, "仪表", cx)
            .min_w_0()
            .child(
                row()
                    .justify_around()
                    .flex_wrap()
                    .child(
                        Gauge::new("battery", battery)
                            .label("电量 %")
                            .min_label("0")
                            .max_label("100"),
                    )
                    .child(
                        Gauge::new("speed", battery * 0.4 + 10.)
                            .range(0.0..=60.0)
                            .size(METRIC_GAUGE_SMALL)
                            .stroke_width(METRIC_GAUGE_SMALL_STROKE)
                            .label("km/h")
                            .color(chart_color(2, cx)),
                    ),
            )
            .child(
                LinearGauge::new("capacity", battery * 1.28)
                    .range(0.0..=128.0)
                    .label("存储空间")
                    .value_suffix(" GB")
                    .min_label("0")
                    .max_label("128 GB"),
            )
            .child(square_slider(&demo.battery, &demo.focus, "电量"))
    }
}
