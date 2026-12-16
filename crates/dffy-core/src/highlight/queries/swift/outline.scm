; Initializers, named by their keyword, with their type, or for an
; extension the type it extends, as @container.

(class_declaration
  name: [
    (type_identifier) @container
    (user_type (type_identifier) @container)
  ]
  body: [
    (class_body (init_declaration "init" @name) @definition.method)
    (enum_class_body (init_declaration "init" @name) @definition.method)
  ])
