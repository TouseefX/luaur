-- Dictionary + array reads/writes on tables with string and integer keys.
local t = {a = 1, b = 2, c = 3}
local arr = {}
for i = 1, 64 do arr[i] = i * 1.5 end
local s = 0.0
for i = 1, 1500000 do
  t.a = t.a + 1
  t.b = t.b + t.a
  s = s + t.b
  local j = (i % 64) + 1
  arr[j] = arr[j] + 1.0
  s = s + arr[j]
end
print(string.format("%d", s))
