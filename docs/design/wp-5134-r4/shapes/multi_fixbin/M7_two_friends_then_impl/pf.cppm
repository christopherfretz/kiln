export module pf; export namespace n { template <class T> class C1 { template <class U> friend class Fresh; friend void fresh(int); }; }
export namespace n { template <class T> class C2 { template <class U> friend class Fresh; friend void fresh(int); }; }
