; Constructors, with their class or trait as @container.

(class_declaration
  name: (name) @container
  body: (declaration_list
    (method_declaration name: (name) @name) @definition.method)
  (#eq? @name "__construct"))

(trait_declaration
  name: (name) @container
  body: (declaration_list
    (method_declaration name: (name) @name) @definition.method)
  (#eq? @name "__construct"))
