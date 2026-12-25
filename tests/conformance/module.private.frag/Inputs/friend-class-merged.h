#pragma once
struct Shared { friend int g(Shared &) { return 1; } int v = 0; };
inline Shared shared;
