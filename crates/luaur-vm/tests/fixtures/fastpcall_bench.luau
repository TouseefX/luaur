-- Compile: luau-compile --binary -O2 --fflags=LuauCompileFastpcall=true
-- The loop is a synthetic microbenchmark, not an end-to-end FPS measurement.
local iterations = 1000000
local function plusone(x) return x + 1 end
local start = os.clock()
local total = 0
for i = 1, iterations do
    local ok, value = pcall(plusone, i)
    assert(ok)
    total += value
end
local elapsed = os.clock() - start
assert(total == 500001500000)
print("FASTPCALL_BENCH_SECONDS", elapsed)
return elapsed
