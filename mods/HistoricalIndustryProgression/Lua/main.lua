-- Save this game's dates. Editing the manifest only affects the next game.
if game.event == "start" then
    state.version = 1
    state.schedule = config
end
assert(state.version == 1, "Unsupported industry schedule")
local goods = state.schedule.goods
local industries = state.schedule.industries

-- Wait for the type itself and every input and output it lists.
local function opens(t)
    local year = industries[t.name] or 0
    for _, names in ipairs({t.inputs, t.outputs}) do
        for _, name in ipairs(names) do
            if (goods[name] or 0) > year then year = goods[name] end
        end
    end
    return year
end

-- Propagate dependencies until stable. A city or the first eligible producer
-- suffices, so a furniture plant can supply goods before refineries exist.
if game.event == "start" then
    for pass = 1, #game.goods do
        local first = {}
        for _, name in ipairs(game.city_products) do first[name] = 0 end
        for _, t in ipairs(game.industries) do
            local year = opens(t)
            for _, name in ipairs(t.outputs) do
                if not first[name] or year < first[name] then first[name] = year end
            end
        end
        local changed = false
        for _, name in ipairs(game.goods) do
            if (first[name] or 0) > (goods[name] or 0) then
                goods[name] = first[name]
                changed = true
            end
        end
        if not changed then break end
    end
end

local previous = state.year or game.year
local year = game.year
if game.event == "load" or year < previous then year = previous end
local news = ""
local function locked(name, date)
    if date > year then return true end
    if previous < date and game.event == "year_changed" then
        if news ~= "" then news = news .. ", " end
        news = news .. name
    end
    return false
end

local closed = {}
for _, t in ipairs(game.industries) do
    if locked(t.name, opens(t)) then
        closed[t.name] = true
        block_industry(t.name)
    end
end
for _, name in ipairs(game.goods) do
    if locked(name, goods[name] or 0) then block_good(name) end
end
for _, site in ipairs(game.sites) do
    if closed[site.industry] then hold_site(site.id) end
end
if news ~= "" then notify("New industries and goods in " .. year .. "\n" .. news) end
state.year = year
