-- Upvalue capture, closure creation and calls through locals.
local function make(a)
  return function(b)
    a = a + b
    return a
  end
end
local acc = 0
for i = 1, 1500000 do
  local f = make(i)
  acc = acc + f(1)
end
print(string.format("%d", acc % 1000000007))
