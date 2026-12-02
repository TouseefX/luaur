-- Numeric for-loop + arithmetic throughput. The core interpreter dispatch loop.
local x = 0.0
for i = 1, 20000000 do
  x = x + 1.5
end
print(string.format("%d", x))
