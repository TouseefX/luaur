-- Function call / return overhead: a hot 2-arg leaf called from a loop.
local function add(a, b) return a + b end
local x = 0.0
for i = 1, 6000000 do
  x = add(x, 1.5)
end
print(string.format("%d", x))
