-- TEMPORARY probe. A thrown error reaches the check-run annotation verbatim.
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
error(string.format("PROBE survivors=%d nextisnil=%s s=%d", n, tostring(next(a) == nil), s), 0)
