#pragma once
namespace n { int a; }
namespace n { template <class T> class C { template <class U> friend class Fresh; friend void fresh(int); }; }
