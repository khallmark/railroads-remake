-- Game Rules. The host sends a fresh draft and a single input on each edit.
local presets = {
    {name="Standard", values={}},
    {name="Easy Money", about="More cash and income, cheaper upkeep.", values={cash={3,1}, fares={1.5,1}, freight={1.5,1}, upkeep={0.5,1}}},
    {name="Hard Times", about="Less cash and income, dearer track and upkeep.", values={cash={0.5,2}, fares={0.75,1}, freight={0.75,1}, track={1.5,1}, upkeep={2,1}, demand=0.75}},
    {name="Boom", about="Production, demand and growth are doubled.", values={production=2, demand=2, growth={2,2}, shrink=false}},
    {name="Long Eras", about="Each year lasts four times as long.", values={year=4}},
    {name="Fast Trains", about="Quicker, stronger engines and shorter stops.", values={speed=1.5, power=2, hills=0.5, curves=0.25, loading=0.5}},
    {name="Quiet Rivals", about="Slow, careful rivals that keep their distance.", values={pace=0.5, head_start=5, clear=1, temper=1, trading=false, bidding=false}},
    {name="Ruthless Rivals", about="Rich, fast rivals that show no mercy.", values={cash={1,3}, pace=3, clear=2, temper=4}},
    {name="Classic Rivals", about="Rivals think as they did in the original.", values={old_rivals=1, choice=1}},
    {name="Train Museum", about="Every engine from the start, and none wears out.", values={any_year=true, choice=5, ageing=0}}
}

local form = {
    title="Game Rules", level=true, presets=presets, tabs={},
    toolbar={
        {label="Save As...", command={op="save_preset"}, tip="Save these rules to use them in other games."},
        {label="Delete", command={op="delete_preset"}, tip="Delete these saved rules."},
        {label="Reset", id="reset", tip="Go back to the standard rules."},
        {label="Surprise Me", id="surprise", tip="Pick a few random rules. Click again for new ones."}
    }
}
local function scale(values, zero, unit)
    local labels = {}
    for i, v in ipairs(values) do
        if v == 0 then labels[i] = zero
        elseif unit == "years" then labels[i] = v .. (v == 1 and " year" or " years")
        elseif unit then labels[i] = "" .. v
        else labels[i] = v == 1 and "Normal" or "x " .. v end
    end
    return {values=values, labels=labels, style="slider"}
end

local PRICE = scale({0, 0.1, 0.25, 0.5, 0.75, 1, 1.25, 1.5, 2, 3, 5, 10}, "Free")
local PAY = scale({0.1, 0.25, 0.5, 0.75, 1, 1.25, 1.5, 2, 3, 5, 10}, "")
local CASH = scale({0.25, 0.5, 0.75, 1, 1.5, 2, 3, 5, 10, 20, 50}, "")
local RATE = scale({0, 0.25, 0.5, 0.75, 1, 1.5, 2, 3, 5, 10}, "None")
local OFTEN = scale({0, 0.25, 0.5, 1, 2, 3, 5, 10}, "Never")
local LONG = scale({0.5, 0.75, 1, 1.5, 2, 3, 4, 6, 8, 12}, "")
local FORCE = scale({0.5, 0.75, 1, 1.25, 1.5, 2, 3, 5}, "")
local EFFECT = scale({0, 0.25, 0.5, 0.75, 1, 1.5, 2, 3}, "None")
local PACE = scale({0, 0.1, 0.25, 0.5, 1, 1.5, 2, 3, 5}, "Stopped")
local START = scale({0, 1, 2, 3, 5, 10, 15, 20, 30, 50}, "None", "years")
-- Zero means no limit in these two, so it is not the least. They stay lists.
local SOLD = scale({0, 10, 15, 20, 25, 30, 40, 50, 75}, "Forever", "years")
local MOST = scale({0, 1, 2, 3, 5, 10, 15, 20, 30, 40, 50, 75, 100}, "No Limit", "")

SOLD.style, MOST.style = nil, nil

local pages, page = {}
local function tab(label)
    page = {label=label, rows={}}
    pages[#pages+1] = page
end
local heading = ""
local function group(label) heading = label end
local function add(key, label, tip, scale, pair, side)
    page.rows[#page.rows+1] = {heading=heading, key=key, label=label, tip=tip, scale=scale, pair=pair, side=side}
    heading = ""
end

tab("Engines")
add("any_year", "All engines from the start", "If selected, every engine can be bought in any year.")
add("sold_for", "Years on Sale", "How long an engine stays on sale.", SOLD)

tab("Money")
group("Income")
add("cash", "Starting Cash", "Cash at the start of a game. Has no effect on a game in progress.", CASH, true)
add("fares", "Passenger and Mail Income", "Money earned for delivering passengers and mail.", PAY, true)
add("freight", "Freight Income", "Money earned for delivering all other goods.", PAY, true)
add("shares", "Industry Income", "Money an industry earns for its owner.", RATE, true)
group("Prices")
add("track", "Track Prices", "Cost of track, bridges and tunnels.", PRICE, true)
add("stations", "Station Prices", "Cost of stations, annexes and upgrades.", PRICE, true)
add("engines", "Engine Prices", "Cost of new trains and engines.", PRICE, true)
add("upkeep", "Train Maintenance", "Cost of keeping trains running.", PRICE, true)
add("industries", "Industry Prices", "Cost of new industries, and the opening bid in industry auctions.", PRICE, true)

tab("World")
group("Economy")
add("year", "Year Length", "Longer years give you more time in each era. Trains keep their speed.", LONG)
add("production", "Production", "How fast cities and industries produce and process goods.", PAY)
add("demand", "Demand", "How fast prices recover after deliveries.", PAY)
group("Growth")
add("growth", "City Growth", "How fast cities grow from deliveries.", RATE, false, 1)
add("growth", "Industry Growth", "How fast industries grow when trains serve them.", RATE, false, 2)
add("shrink", "Cities and industries can shrink", "If selected, places without train service get smaller.")
group("Events")
add("news", "News Events", "How often events change the prices of goods or shares.", OFTEN)
add("mayors", "Mayor Offers", "How often mayors offer cash for a delivery.", OFTEN)
add("patents", "Patents", "How often patents come up for auction.", OFTEN)

tab("Trains")
group("Performance")
add("speed", "Speed", "Top speed of all engines.", FORCE)
add("power", "Power", "How much engines can pull before they slow down.", FORCE)
add("hills", "Hills", "How much hills slow trains down.", EFFECT)
add("curves", "Curves", "How much curves slow trains down.", EFFECT)
add("loading", "Loading Time", "How long it takes to load and unload cars.", EFFECT)
group("Fleet")
add("long_passenger_cars", "Long passenger cars", "Use longer steel passenger and mail cars on new trains, when adding cars or changing engines.")
add("ageing", "Engine Wear", "How fast engines wear out. Old engines are slower and cost more to maintain.", EFFECT)
group("Signals")
add("old_ways", "Train Routing", "Smart trains plan ahead and wait less. Classic trains only check the next signal.", {labels={"Smart", "Classic"}, style="segments"})

tab("Rivals")
group("Strategy")
add("old_rivals", "Rival AI", "Smart rivals work out the profit of a line or train before they buy it.", {labels={"Smart", "Classic"}, style="segments"})
add("choice", "Engine Choice", "How rivals pick from the engines you allow them.", {labels={"Best for the Job", "Newest", "Fastest", "Strongest", "Cheapest", "Favorites"}})
add("pace", "Pace", "How fast rivals build and buy.", PACE)
add("head_start", "Your Head Start", "How long rivals wait before they start building.", START)
add("clear", "Avoid Your Cities", "When rivals stay away from cities you already serve.", {labels={"Early Years", "Always", "Never"}, style="segments"})
add("temper", "Temper", "How aggressive rivals are with shares and at auctions.", {labels={"Normal", "Careful", "Fair", "Bold", "Ruthless"}})
group("Limits")
add("most_trains", "Train Limit", "The most trains each rival can have.", MOST)
add("most_stations", "Station Limit", "The most stations each rival can have.", MOST)
group("Finance")
add("trading", "Rivals buy shares", "If selected, rivals buy shares in other railroads, including yours.")
add("bidding", "Rivals bid at auctions", "If selected, rivals bid for industries and patents.")

local function nearest(values, v)
    local best, distance = 1, 1e20
    for i,x in ipairs(values) do
        local diff = (x-v)*(x-v)
        if diff < distance then best, distance = i, diff end
    end
    return best
end

-- A random set starts at standard, keeps the engine lists, and avoids changing
-- the routing and AI implementations. Use a private stream for reproducibility.
local function surprise()
    local seed = event.seed
    local function roll(n)
        seed = (seed * 48271) % 2147483647
        return seed % n
    end
    local pool, result = {}, {}
    for _,p in ipairs(pages) do
        for _,r in ipairs(p.rows) do
            if r.key ~= "old_ways" and r.key ~= "old_rivals" then pool[#pool+1] = r end
            result[r.key] = defaults[r.key]
        end
    end
    for i=1,5+roll(6) do
        local r = pool[1+roll(#pool)]
        local key, s = r.key, r.scale
        local function near(v)
            local values = s.values
            local mid = (#values-1)//2
            local k = v == 0 and mid+1+roll(mid+1) or nearest(values,v)+3-roll(7)
            return values[k<1 and 1 or k>#values and #values or k]
        end
        if not s then result[key] = not result[key]
        elseif not s.values then result[key] = roll(#s.labels)
        elseif r.pair then
            local v = near(1)
            result[key] = {v, key == "cash" and near(1) or v}
        elseif r.side then result[key][r.side] = near(1)
        else result[key] = near(defaults[key]) end
    end
    return result
end
if event.id == "reset" then form.reset = true end
if event.id == "surprise" then form.patch = surprise() end

for i,p in ipairs(pages) do
    local tab = {label=p.label, rows={}, split=i==2 and 40 or 52, changes=0}
    if i == 1 then tab.engines = {sides={"You","Rivals"}, select="Select All", clear="Clear All"} end
    if i == 2 then tab.columns = {"You","Rivals"} end
    form.tabs[i] = tab
    if tab.engines and #draft.off[1]+#draft.off[2] > 0 then tab.changes = 1 end
    for j,r in ipairs(p.rows) do
        local key, s = r.key, r.scale
        local undo = "reset:" .. key .. (r.side or "")
        local row = {heading=r.heading, label=r.label, tip=r.tip, reset=undo, items={}}
        tab.rows[j] = row
        if event.id == undo then
            local value = defaults[key]
            if r.side then
                draft[key][r.side] = value[r.side]
                value = draft[key]
            end
            form.patch = {[key]=value}
        end
        for n=1,r.pair and 2 or 1 do
            local side = r.pair and n or r.side
            local id = side and key .. side or key
            local v, base = draft[key], defaults[key]
            if side then v, base = v[side], base[side] end
            if v ~= base then row.changed = true end
            if s then
                row.items[n] = {id=id, options=s.labels, style=s.style,
                    selected=s.values and nearest(s.values,v) or v+1,
                    normal=s.values and nearest(s.values,base) or base+1}
            else
                row.items[n] = {id=id, checked=v, label=v and "On" or "Off"}
            end
            if event.id == id then
                local value = not v
                if s then value = s.values and s.values[event.index] or event.index-1 end
                if side then
                    draft[key][side] = value
                    value = draft[key]
                end
                form.patch = {[key]=value}
            end
        end
        if row.changed then tab.changes = tab.changes+1 end
    end
end

-- Commands on this page act on the live game even if the draft is cancelled.
if game then
    local rows = {}
    form.tabs[#form.tabs+1] = {label="Right Now", rows=rows, split=24,
        notice="These changes happen at once. Cancel does not undo them."}
    local function line(label,items,tip,heading)
        rows[#rows+1] = {label=label,items=items,tip=tip,heading=heading}
    end
    local function button(label,command,disabled,tip)
        return {label=label,command=command,disabled=disabled,tip=tip}
    end
    local function picker(id,list)
        local labels = {}
        for i,v in ipairs(list) do labels[i] = id=="company" and v.id==0 and "You" or v.name end
        local k = choices[id] or 1
        if not list[k] then k = 1 end
        return {id=id, options=labels, selected=k}, list[k]
    end
    local who,p = picker("company",game.players)
    if p then
        line("Railroad", {who}, "Cash " .. money(p.cash) .. ", " .. p.trains .. (p.trains==1 and " train" or " trains"), "Railroads")
        local cash = {}
        for i,v in ipairs({-1000000,-100000,100000,1000000,10000000}) do
            cash[i]=button((v < 0 and "- " .. money(-v) or "+ " .. money(v)),
                {op="cash",player=p.id,amount=v},false,"Add cash or take it away.")
        end
        line("Cash",cash)
        line("Trains",{button("Renew",{op="renew",player=p.id},p.trains==0,"Renew every train on this railroad.")})
        line("Rivals",{
            button("Add Rival",{op="add_rival"},not game.can_add,"Add a rival with a depot."),
            button("Remove",{op="remove",player=p.id},p.id==0,"Remove the railroad and pay its shareholders."),
            button("Take Over",{op="take_over",player=p.id},p.id==0,"Take over the selected rival.")
        })
    end
    local function place(label,id,list,sizes,heading)
        local select,town = picker(id,list)
        if town then
            line(label,{
                select,
                button("Larger",{op="resize",place=town.id,larger=true},town.level+1>=#sizes),
                button("Smaller",{op="resize",place=town.id,larger=false},town.level==0),
                button("Fill Storage",{op="fill",place=town.id})
            },sizes[town.level+1],heading)
        end
    end
    place("City","town",game.cities,{"Village","Town","City","Metropolis"},"Places")
    place("Industry","works",game.industries,{"Small","Medium","Large"})
    line("News",{button("News Event",{op="news"}),button("Mayor Offer",{op="mayor"}),
        button("Patent",{op="patent"},game.auction)},nil,"World")
    local skip = {}
    for i,n in ipairs({1,12,60,120,300}) do
        skip[i]=button("Skip " .. ({"a Month","a Year","5 Years","10 Years","25 Years"})[i],
            {op="skip",months=n},game.over,"Skip ahead without bidding or seeing news from that period.")
    end
    local months = {"January","February","March","April","May","June","July","August","September","October","November","December"}
    line("Time",skip,"Now " .. (months[game.month] or "January") .. " " .. game.year)
    line("Routing",{{options={"Easy","Medium"},style="segments",selected=game.routing>0 and 2 or 1,command={op="routing"}},
        {checked=game.unlimited,label="Unlimited money for you",command={op="unlimited"}}})
end
return form
