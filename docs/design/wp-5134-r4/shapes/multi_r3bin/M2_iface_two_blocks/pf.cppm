export module pf; export namespace n { int a; }
export namespace n { template <class T> class C { template <class U> friend class Fresh; friend void fresh(int); }; }
