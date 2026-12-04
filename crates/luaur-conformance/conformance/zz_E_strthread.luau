-- shrinking strings should be robust against an OOM
do
    local count = 100000
    a = {}

    for i = 1,count do a[tostring(count)] = i end
    table.clear(a);

    setblockallocations(true)
    collectgarbage()
    setblockallocations(false)
end

-- shrinking thread stacks should be robust against an OOM
do
    function recurse(n, ...) return n <= 1 and (1 + #{...}) or recurse(n-1, table.unpack(table.create(4000, 1))) + 1 end
    recurse(100)

    setblockallocations(true)
    collectgarbage()
    setblockallocations(false)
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