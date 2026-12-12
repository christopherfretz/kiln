module pf;
namespace n { struct D { template <class U> friend class Fresh; friend void fresh(int); }; }
namespace n { template <class U> class Fresh {}; void fresh(int); }
n::Fresh<int>* p;
