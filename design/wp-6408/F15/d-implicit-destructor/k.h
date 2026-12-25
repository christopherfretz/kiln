#pragma once
struct B { virtual ~B() {} };
struct K : B { virtual int key(); };
