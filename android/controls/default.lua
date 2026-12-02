-- Offsets and sizes are dp, measured inward from the named safe-area corner.
local zh = language == "zh-CN"
local function hold(label, description, anchor, x, y, binding)
    return { label = label, description = description, anchor = anchor, x = x, y = y,
             width = 48, height = 48, on_press = "press " .. binding,
             on_release = "release " .. binding }
end

return {
    hold("W", zh and "前进" or "Forward",  "bottom_left", 68, 72, "W"),
    hold("A", zh and "向左" or "Left",     "bottom_left", 16, 20, "A"),
    hold("S", zh and "后退" or "Backward", "bottom_left", 68, 20, "S"),
    hold("D", zh and "向右" or "Right",    "bottom_left", 120, 20, "D"),
    hold(zh and "跳" or "Jump", zh and "跳跃" or "Jump", "bottom_right", 16, 72, "Space"),
    hold(zh and "包" or "Bag", zh and "背包" or "Inventory", "bottom_right", 68, 72, "E"),
    hold(zh and "挖" or "Dig", zh and "挖掘" or "Attack or dig", "bottom_right", 68, 20, "MouseLeft"),
    hold(zh and "放" or "Use", zh and "放置" or "Use or place", "bottom_right", 16, 20, "MouseRight"),
}
