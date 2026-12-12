export module pf; export namespace n { template <class T> class C { template <class U> friend class Fresh; friend void fresh(int); }; }
export namespace n { template <class U> class Fresh {}; void fresh(int); }
