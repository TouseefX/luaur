-- TEMPORARY: does __mode reach traversetable? Make a table full-weak ('vk'), fill it
-- with collectable keys AND values, drop all external references, collect twice.
local keep = {}
local a = {}
setmetatable(a, {__mode = 'vk'})
for i = 1, 10 do
  local k = newproxy(true)
  a[k] = newproxy(true)
end
-- nothing outside holds those proxies
collectgarbage()
collectgarbage()
local n = 0
for k, v in pairs(a) do n = n + 1 end
error("MTEST members=" .. tostring(n), 0)
