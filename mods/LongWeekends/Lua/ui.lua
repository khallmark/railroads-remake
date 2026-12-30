-- A separate, small mod. Only the two fields returned here can change.
local patch
if event.id == "slow" then
    patch = { year = draft.year == config.slow and 1 or config.slow }
elseif event.id == "fares" then
    patch = { fares = { event.index, draft.fares[2] } }
end
local fare = draft.fares[1]
return {
    title = "Long Weekends", compact = true,
    patch = patch,
    tabs = {{ label = "Passenger service", rows = {
        { items = {{ id = "slow", label = "Longer years", checked = draft.year == config.slow }} },
        { label = "Your ticket income", items = {{
            id = "fares", options = {"Normal", "Double", "Triple"},
            selected = fare >= 2.5 and 3 or fare >= 1.5 and 2 or 1
        }} }
    }}}
}
