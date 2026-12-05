#pragma once
using L1 = struct { decltype([]{}) m; };
using L2 = struct { int a[([]{ return 2; }())]; };
using L3 = struct { static_assert([]{ return true; }()); int x; };
using L4 = struct { struct { decltype([]{}) m; } n; };
using L5 = struct { enum { Q = []{ return 1; }() } e; };
using L6 = struct { int b : []{ return 3; }(); };
using Ok = struct { int x; };
