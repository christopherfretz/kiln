// [temp.friend] (WP-4386): the read-only enclosing-template dependency walk
// over nested lambdas in a friend's requires-clause must stay linear in
// nesting depth (both for nested init-captures and nested `decltype` lambda
// parameters). An exponential double-walk (2^24 visits) would time out.
//@ expect: compile-ok
//@ std: c++20
//@ oracle: gcc
//@ skip(clang): clang 19 crashes in handleLambdaNumbering on nested decltype lambda parameters inside friend requires-clauses (clang 22 and g++-16 accept)

template <class T> struct DeepInitCapture {
  template <class U>
  requires (
      [x01 =
       [x02 =
        [x03 =
         [x04 =
          [x05 =
           [x06 =
            [x07 =
             [x08 =
              [x09 =
               [x10 =
                [x11 =
                 [x12 =
                  [x13 =
                   [x14 =
                    [x15 =
                     [x16 =
                      [x17 =
                       [x18 =
                        [x19 =
                         [x20 =
                          [x21 =
                           [x22 =
                            [x23 =
                             [x24 = 1]() { return 1; }()
                            ]() { return 1; }()
                           ]() { return 1; }()
                          ]() { return 1; }()
                         ]() { return 1; }()
                        ]() { return 1; }()
                       ]() { return 1; }()
                      ]() { return 1; }()
                     ]() { return 1; }()
                    ]() { return 1; }()
                   ]() { return 1; }()
                  ]() { return 1; }()
                 ]() { return 1; }()
                ]() { return 1; }()
               ]() { return 1; }()
              ]() { return 1; }()
             ]() { return 1; }()
            ]() { return 1; }()
           ]() { return 1; }()
          ]() { return 1; }()
         ]() { return 1; }()
        ]() { return 1; }()
       ]() { return 1; }()
      ]() { return 1; }() + static_cast<int>(sizeof(U)) > 0)
  friend void deep_init_cap(DeepInitCapture, U) {}
};

template <class T> struct DeepDecltypeParam {
  template <class U>
  requires (sizeof(decltype(
      [](decltype(
       [](decltype(
        [](decltype(
         [](decltype(
          [](decltype(
           [](decltype(
            [](decltype(
             [](decltype(
              [](decltype(
               [](decltype(
                [](decltype(
                 [](decltype(
                  [](decltype(
                   [](decltype(
                    [](decltype(
                     [](decltype(
                      [](decltype(
                       [](decltype(
                        [](decltype(
                         [](decltype(
                          [](decltype(
                           [](decltype(
                            [](decltype(
                             [](int) {}
                            )) {}
                           )) {}
                          )) {}
                         )) {}
                        )) {}
                       )) {}
                      )) {}
                     )) {}
                    )) {}
                   )) {}
                  )) {}
                 )) {}
                )) {}
               )) {}
              )) {}
             )) {}
            )) {}
           )) {}
          )) {}
         )) {}
        )) {}
       )) {}
      )) {}
  )) + sizeof(U) > 0)
  friend void deep_decltype_param(DeepDecltypeParam, U) {}
};

void instantiate() {
  DeepInitCapture<int> a;
  DeepInitCapture<double> b;
  (void)a;
  (void)b;
  DeepDecltypeParam<int> c;
  DeepDecltypeParam<double> d;
  (void)c;
  (void)d;
}
