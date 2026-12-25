#pragma once
struct K { virtual int key(); virtual K &operator=(const K &) = default; };
