-- Numeric loop: the case native code generation should win most on.
local acc = 0
for i = 1, 20000000 do
    acc = acc + i * 2 - (i % 7)
end
print(acc)
