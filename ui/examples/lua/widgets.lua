local ui = require("bamboo.ui")
local platform = require("bamboo.platform")

local name = ui.state("竹林生存")
local paused = ui.state(false)
local progress = ui.state(0.25)

local panel = {
    gap = 14,
    padding = 20,
    min_width = 250,
    grow = true,
    background = "#272334",
    border_width = 1,
    border_color = "#484057",
    radius = 8,
}

local primary_button = {
    style = {
        background = "#DEBB7F",
        foreground = "#221A15",
        border_width = 0,
        radius = 4,
    },
    hover = "#EBCF9C",
    pressed = "#C7A269",
}

local details = ui.column({
    ui.text("实例名称", {font_weight = "semibold"}),
    ui.input({
        label = "实例名称",
        value = name,
        placeholder = "输入实例名称",
        style = {
            background = "#1C1927",
            border_color = "#655978",
            radius = 4,
        },
    }),
    ui.text(function()
        local value = name:get()
        return value == "" and "尚未命名" or "当前实例 - " .. value
    end, {foreground = "#C2B6CD"}),
}, panel)

local transfer = ui.column({
    ui.row({
        ui.text("进度预览", {font_weight = "semibold"}),
        ui.text(function()
            return ("%d%%"):format(math.floor(progress:get() * 100))
        end, {foreground = "#DEBB7F"}),
    }, {justify = "between", align = "center"}),
    ui.progress(progress, {
        label = "预览进度",
        fill = "#DEBB7F",
        style = {height = 8, border_width = 0, radius = 4, background = "#1C1927"},
    }),
    ui.checkbox("暂停推进", {checked = paused}),
    ui.row({
        ui.button("推进", function()
            progress:set(math.min(1, progress:get() + 0.25))
        end, {
            disabled = function() return paused:get() or progress:get() == 1 end,
            style = primary_button.style,
            hover = primary_button.hover,
            pressed = primary_button.pressed,
        }),
        ui.button("重置", function()
            name:set("竹林生存")
            paused:set(false)
            progress:set(0)
        end),
    }, {gap = 8}),
}, panel)

return ui.window({title = "Bamboo - Lua Widgets", width = 672, height = 380}, ui.column({
    ui.row({
        ui.column({
            ui.text("实例任务预览", {
                font_size = 26, line_height = 34, font_weight = "semibold",
            }),
            ui.text("Lua 布局示例 - " .. platform.os, {foreground = "#C2B6CD"}),
        }, {gap = 4}),
        ui.button("关闭", ui.close),
    }, {align = "center", justify = "between", gap = 12}),
    ui.row({details, transfer}, {gap = 14, wrap = true}),
}, {
    padding = 24,
    gap = 20,
    min_height = 380,
    background = "#1C1927",
    foreground = "#F7F1FA",
}))
