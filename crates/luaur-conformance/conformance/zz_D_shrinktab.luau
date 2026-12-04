-- shrinking tables reduce their capacity; confirming the shrinking is difficult but we can at least test the surface level behavior
a = {}; setmetatable(a, {__mode = 'ks'})
for i=1,lim do a[{}] = i end
collectgarbage()
assert(next(a) == nil)

-- shrinking a table should be robust against an OOM
do
    local count = 100000
    local extra = 1000
    a = {}
    setmetatable(a, {__mode = 'ks'})

    -- items to be collected
    for i = 1,count do a[{}] = i end

    -- items that will still be reachable
    for i = 1,extra do a[tostring(i)] = {} end

    setblockallocations(true)
    collectgarbage()
    setblockallocations(false)

    for k,v in a do assert(type(k) == "string") end
end

-- testing userdata
collectgarbage("stop")   -- stop collection
local u = newproxy(true)
local s = 0
local a = {[u] = 0}; setmetatable(a, {__mode = 'vk'})
for i=1,10 do a[newproxy(true)] = i end
-- for k in pairs(a) do assert(getmetatable(k) == getmetatable(u)) end
local a1 = {}; for k,v in pairs(a) do a1[k] = v end
for k,v in pairs(a1) do a[v] = k end
for i =1,10 do assert(a[i]) end
getmetatable(u).a = a1
getmetatable(u).u = u
do
  local u = u
  getmetatable(u).__gc = function (o)
    assert(a[o] == 10-s)
    assert(a[10-s] == nil) -- udata already removed from weak table
    assert(getmetatable(o) == getmetatable(u))
    assert(getmetatable(o).a[o] == 10-s)
    s=s+1
  end
end
a1, u = nil
assert(next(a) ~= nil)
collectgarbage()
-- assert(s==11)
collectgarbage()
io.stderr:write(string.format("PROBE survivors=%d nextisnil=%s s=%d\n", (function() local n=0 for k,v in pairs(a) do n=n+1 end return n end)(), tostring(next(a)==nil), s))
error("probe-report", 0)