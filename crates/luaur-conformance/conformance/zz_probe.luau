-- TEMPORARY probe. Reports via error() so the text reaches the job log.
local V = tonumber(os.getenv("PROBE_V") or "1") or 1
local out = {}
local function emit(...)
  local t = {...}
  local parts = {}
  for i = 1, select('#', ...) do parts[i] = tostring(t[i]) end
  out[#out+1] = table.concat(parts, " ")
end

collectgarbage("stop")
local u = newproxy(true)
local s = 0
local a = {[u] = 0}; setmetatable(a, {__mode = 'vk'})
for i=1,10 do a[newproxy(true)] = i end
local a1 = {}; for k,v in pairs(a) do a1[k] = v end
for k,v in pairs(a1) do a[v] = k end
for i =1,10 do assert(a[i]) end
getmetatable(u).a = a1
getmetatable(u).u = u
do
  local u = u
  getmetatable(u).__gc = function (o) s = s + 1 end
end
a1, u = nil
assert(next(a) ~= nil)
collectgarbage()
collectgarbage()
local n = 0
for k,v in pairs(a) do n = n + 1 end
emit("V", V, "survivors_after_2", n, "next_is_nil", tostring(next(a) == nil))

if V == 2 then
  -- is the assert the failure, or something after it?
  collectgarbage("stop")
  local u2 = newproxy(true)
  setmetatable(getmetatable(u2), {__mode = "v"})
  getmetatable(u2).__gc = function (o) end
  collectgarbage()
  emit("V2", "after_block1_ok")
end

if V == 3 then
  -- errors during collection / subsequent blocks
  emi = nil
end

error("PROBE|" .. table.concat(out, " || "), 0)
