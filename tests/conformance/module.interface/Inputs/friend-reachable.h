#pragma once
namespace header { struct E; int g(E &); struct E { friend int g(E &); int v = 0; }; inline int g(E &) { return 1; } }
