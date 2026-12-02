-- Coroutine create/resume/yield churn.
local function worker(n)
  local acc = 0
  for i = 1, n do
    acc = acc + coroutine.yield(i)
  end
  return acc
end
local total = 0
for round = 1, 20000 do
  local co = coroutine.create(worker)
  local ok, v = coroutine.resume(co, 3)
  while coroutine.status(co) ~= "dead" do
    local ok2, nv = coroutine.resume(co, v + 1)
    if not ok2 then break end
    v = nv
  end
  total = total + v
end
print(string.format("%d", total % 1000000007))
