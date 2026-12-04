-- Table field/index access and a call per iteration.
local t = { n = 0 }
local function bump(x)
    t.n = t.n + x
    return t.n
end
for i = 1, 3000000 do
    bump(1)
end
print(t.n)
