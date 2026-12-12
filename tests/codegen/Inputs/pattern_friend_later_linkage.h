#pragma once
namespace n { template <class T> struct C { friend void fresh(int); }; }
template <class T> struct D { friend void cfresh(int); };
