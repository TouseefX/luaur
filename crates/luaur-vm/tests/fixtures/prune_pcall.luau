-- Synthetic microbenchmark, not Android FPS. Run with Luau 0.746 -O2,
-- with LuauCompileFastpcall=true and LuauFastpcall=false to benchmark
-- ordinary pcall fallback. Checks both success and protected error behaviour.
local objects = {}
for i = 1, 1500 do objects[i] = setmetatable({}, {__index=function(_, key) if key == 'Parent' then return true end end}) end
local function parent(i) return i.Parent end
local broken = setmetatable({}, {__index = function() error("destroyed") end})
assert(not pcall(parent, broken))
assert(not pcall(function() return broken.Parent end))
assert(pcall(parent, { Parent = nil }))
local function run(useShared)
    local hits = 0
    local t = os.clock()
    for _ = 1, 500 do
        for _, i in objects do
            local ok
            if useShared then ok = pcall(parent, i) else ok = pcall(function() return i.Parent end) end
            if ok then hits += 1 end
        end
    end
    return hits, os.clock()-t
end
for i = 1, 6 do
    local a, x = run(false); local b, y = run(true)
    assert(a == 750000 and b == a)
    print(x, y)
end
