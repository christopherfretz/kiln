export module non_c_typedef_lambda;

export using L1 = struct { decltype([]{}) m; };
export using L2 = struct { int a[([]{ return 2; }())]; };
export using L3 = struct { static_assert([]{ return true; }()); int x; };
export using L4 = struct { struct { decltype([]{}) m; } n; };
export using L5 = struct { enum { Q = []{ return 1; }() } e; };
export using L6 = struct { int b : []{ return 3; }(); };
export using Ok = struct { int x; };
