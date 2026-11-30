local ui = require("bamboo.ui")

local source = ui.state("official")
local limit = ui.state(4)
local verify = ui.state(true)
local tinted = true
local moonlight = {
    canvas = "#252B34",
    surface = "#2E3641",
    surface_raised = "#363F4D",
    surface_hover = "#36404D",
    surface_pressed = "#3C4756",
    surface_selected = "#36495E",
    on_selected = "#D8E6FE",
    surface_disabled = "#303742",
    border = "#4B5768",
    border_control = "#899AB0",
    text = "#E9EDF4",
    text_muted = "#BEC9D6",
    text_disabled = "#8998AB",
    accent = "#B0C9F5",
    accent_hover = "#C0D6FC",
    accent_pressed = "#A5BEEC",
    on_accent = "#212B3C",
    focus_ring = "#BDD3FA",
    memory_used = "#8CA7CE",
    memory_allocated = "#B0C9F5",
    success = "#88DAB4",
    warning = "#F4C47C",
    danger = "#FFADB5",
    danger_hover = "#FFBBC3",
    danger_pressed = "#F3A0A9",
    info = "#A6CEF5",
    scrim = "#00000088",
    shadow = "#0000004A",
}
ui.setTheme(moonlight)

local choices = {
    {value = "official", label = "官方源"},
    {value = "mirror", label = "镜像源"},
    {value = "auto", label = "自动选择"},
}

local notes = {}
for i = 1, 6 do
    notes[i] = ui.text(("日志 %d - 设置预览"):format(i))
end

return ui.window({title = "Bamboo - Lua Settings", width = 520, height = 435}, ui.column({
    ui.row({
        ui.text("下载与内存", {font_size = 24, line_height = 32, font_weight = "semibold"}),
        ui.row({
            ui.button("切换配色", function()
                tinted = not tinted
                ui.setTheme(tinted and moonlight or nil)
            end),
            ui.button("关闭", ui.close),
        }, {gap = 8}),
    }, {align = "center", justify = "between"}),
    ui.text("下载源"),
    ui.select({label = "下载源", items = choices, value = source}),
    ui.switch("检查文件完整性", {checked = verify}),
    ui.text(function() return ("最大内存 - %.1f GiB"):format(limit:get()) end),
    ui.slider({label = "最大内存", min = 1, max = 12, step = 0.5, value = limit}),
    ui.scroll(ui.column(notes, {gap = 8}), {
        height = 84, padding = 8, border_width = 1,
    }),
    ui.button("恢复预设", function()
        source:set("official")
        limit:set(4)
        verify:set(true)
    end),
}, {padding = 24, gap = 10}))
