//! Sizes of the charts.
//!
//! Each group carries the built-in values and the ones of the other visual
//! profiles as constants.

/// Charts and plots.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChartMetrics {
    /// Space around the content of a chart.
    pub padding: f32,
    /// Height of the title line.
    pub title: f32,
    /// Height of a legend line.
    pub legend: f32,
    /// Height of the labels under the horizontal axis.
    pub x_labels: f32,
    /// Side of a legend swatch.
    pub swatch: f32,
    /// Largest radius of a bubble.
    pub bubble_max: f32,
    /// Height of a funnel label.
    pub funnel_label: f32,
    /// Room kept around a radar chart for its labels.
    pub radar_label_room: f32,
    /// Width of a flow node.
    pub sankey_node: f32,
    /// Space between flow nodes.
    pub sankey_node_gap: f32,
    /// Height of a sparkline.
    pub sparkline: f32,
    /// Space between a surface plot and its legend.
    pub surface_legend_gap: f32,
}

impl ChartMetrics {
    /// The built-in look.
    pub const MATERIAL3: Self = Self {
        padding: 8.0,
        title: 28.0,
        legend: 24.0,
        x_labels: 20.0,
        swatch: 10.0,
        bubble_max: 22.0,
        funnel_label: 14.0,
        radar_label_room: 28.0,
        sankey_node: 12.0,
        sankey_node_gap: 10.0,
        sparkline: 32.0,
        surface_legend_gap: 16.0,
    };
    /// `MD3Glass`.
    pub const GLASS: Self = Self {
        padding: 12.0,
        title: 32.0,
        legend: 24.0,
        x_labels: 20.0,
        swatch: 10.0,
        bubble_max: 22.0,
        funnel_label: 14.0,
        radar_label_room: 28.0,
        sankey_node: 14.0,
        sankey_node_gap: 12.0,
        sparkline: 32.0,
        surface_legend_gap: 16.0,
    };
    /// `MD3Crisp`.
    pub const CRISP: Self = Self {
        padding: 8.0,
        title: 24.0,
        legend: 20.0,
        x_labels: 18.0,
        swatch: 8.0,
        bubble_max: 18.0,
        funnel_label: 12.0,
        radar_label_room: 24.0,
        sankey_node: 8.0,
        sankey_node_gap: 8.0,
        sparkline: 24.0,
        surface_legend_gap: 12.0,
    };
    /// `MD3Minimal`.
    pub const MINIMAL: Self = Self {
        padding: 4.0,
        title: 24.0,
        legend: 20.0,
        x_labels: 18.0,
        swatch: 8.0,
        bubble_max: 20.0,
        funnel_label: 12.0,
        radar_label_room: 24.0,
        sankey_node: 6.0,
        sankey_node_gap: 10.0,
        sparkline: 28.0,
        surface_legend_gap: 12.0,
    };
}
