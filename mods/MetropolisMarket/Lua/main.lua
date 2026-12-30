-- A competing rule with no calendar dates. Recheck the market each new year.
if game.event == "start" then
    state.required = config.metropolises
    state.open = false
end
if game.event ~= "load" and not state.open then
    local count = 0
    for _, city in ipairs(game.cities) do
        if city.level >= 3 then count = count + 1 end
    end
    state.open = count >= state.required
    if state.open and game.event == "year_changed" then
        notify("The metropolis requirement for automobiles has been met.")
    end
end

if not state.open then
    for _, name in ipairs(game.goods) do
        if name == "Automobiles" then block_good(name) end
    end
    for _, t in ipairs(game.industries) do
        if t.name == "Automobile Factory" then block_industry(t.name) end
    end
    for _, site in ipairs(game.sites) do
        if site.industry == "Automobile Factory" then hold_site(site.id) end
    end
end
