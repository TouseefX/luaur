-- String concatenation, sub, len and byte iteration.
local acc = 0
for i = 1, 150000 do
  local s = string.rep("abcdef", 8) .. string.sub("0123456789", 2, 6)
  acc = acc + #s
  for j = 1, #s, 3 do
    acc = acc + string.byte(s, j)
  end
end
print(string.format("%d", acc % 1000000007))
