# Roadmap de brisa

**Objetivo:** convertir brisa en una terminal para Windows **mejor que Warp**, creciendo de forma gradual y sostenible, sin perder su alma: **binario pequeño, arranque instantáneo, cero dependencias obligatorias y Windows-first**.

> Fase actual: **1.0** (base sólida: bloques, historial, autocompletado, resaltado, modo consola + GUI nativa).

---

## Principios que no se negocian

| Principio | Qué significa en la práctica |
|-----------|------------------------------|
| **Velocidad ante todo** | Arranque < 100 ms, escritura sin lag, renderizado inmediato. |
| **Windows-first** | Target principal es Windows 10 1809+ / 11 (Win32, VT sequences, GDI). Linux/macOS son secundarios. |
| **Cero dependencias obligatorias** | El núcleo solo usa `std` + llamadas directas a la API de sistema. Las dependencias opcionales (IA, sincronización, plugins) se activan detrás de feature flags o binarios separados. |
| **Un comando a la vez, bloques persistentes** | Como Warp: cada comando es un bloque con salida, código de escape y duración. |
| **Compatible con tu shell** | cmd.exe, PowerShell, Git Bash, etc. Brisa es el "contenedor", no reemplaza al intérprete. |

---

## Fase 1.0 — Actual ✅ (base sólida)

Ya entregado:
- Bloques de comandos con directorio, rama de git, hora, resaltado y código de salida.
- Sugerencias del historial en gris (`→` / `Fin`).
- Resaltado de sintaxis (comando verde/rojo, opciones cian, cadenas amarillo).
- Autocompletado con menú (`Tab` / `Shift+Tab`) de comandos y rutas.
- Panel de historial con filtro en vivo (`Ctrl+R`).
- Programas interactivos (vim, ssh, node, python).
- Comandos internos: `cd`, `set`/`export`, `cls`/`clear`, `history`, `exit`.
- Historial en `%USERPROFILE%\.brisa_history`.
- Modo consola (Win32 API) y GUI nativa (Win32 + GDI, ventana propia).

---

## Fase 1.1 — Cimiento y pulido (meses 1–2)

**Objetivo:** que brisa sea *estable y agradable de usar a diario* antes de añadir funcionalidad nueva.

### Características
- [&#x1F5F8;] **Archivo de configuración** (`%USERPROFILE%\.brisa\brisa.toml` o `brisa.conf`): tema, fuente, tamaño de fuente, shell por defecto, historial máximo, comportamientos. Sustituye/reduce la dependencia de variables de entorno.
- [&#x1F5F8;] **Temas integrados**: oscuro (por defecto), claro, y uno inspirado en Warp. Seleccionable desde config y con atajo rápido.
- [&#x1F5F8;] **Manejo robusto de resize**: la GUI y el modo consola deben redibujar bien al cambiar el tamaño de ventana (aunque Windows Terminal ya lo gestiona, la ventana propia de brisa debe aguantar).
- [&#x1F5F8;] **Corrección de bugs del portapapeles** (`Ctrl+Shift+C`/`Ctrl+V`) y de `paste` en GUI.
- [&#x1F5F8;] **Restauración limpia de la consola** al salir (modes, codepage, cursor) incluso ante panics o `Ctrl+C` abrupto.
- [&#x1F5F8;] **Soporte de emoji y Unicode completo** en la GUI (actualmente puede faltar glifo en Cascadia/Consolas; fallback automático a fuente del sistema).
- [&#x1F5F8;] **Tests básicos**: tests unitarios de `colors()`, `expand_env()`, `complete_path()`, `git_branch()` y parseo de teclas. CI con `cargo test` y `cargo clippy`.

### Criterio de "listo para la 1.1"
> Puedo usar brisa como mi terminal principal en Windows durante una semana sin encontrar bugs que bloqueen el trabajo.

---

## Fase 1.2 — Productividad del desarrollador (meses 3–4)

**Objetivo:** reducir la escritura repetitiva y recuperar lo que se pierde al no cargar perfiles de shell.

### Características
- [&#x1F5F8;] **Alias y funciones persistentes**: `alias ll=ls -la` guardados en el archivo de config. Brisa los expande antes de ejecutar (en cmd y PowerShell, donde no hay doskey/$PROFILE).
- [ ] **Historial compartido entre sesiones**: ya se guarda en archivo; añadir límite configurable y deduplicación inteligente.
- [ ] **Búsqueda avanzada en historial**: `Ctrl+R` con vista previa, navegación por fecha y por directorio (ver en qué carpeta ejecuté `npm install`).
- [ ] **Completado de argumentos de comandos comunes** ("command prediction"): `git ` → sugiere `commit`, `push`, `status`; `cargo ` → `build`, `run`, `test`. Tabla interna de los 30–50 comandos más usados en Windows.
- [ ] **Bloques colapsables/expandibles**: ocultar salida de bloques largos para limpiar la vista (como Warp).
- [ ] **Copiar salida de bloque** también en modo consola (selección con mouse o `Ctrl+Shift+C` sobre el último bloque).
- [ ] **Variables de sesión**: `set FOO=bar` persiste entre comandos dentro de la misma sesión de brisa (actualmente se pierde en algunos shells).

### Criterio de "listo para la 1.2"
> Escribo un 30 % menos de teclas al día y mis comandos frecuentes tienen autocompletado de argumentos.

---

## Fase 2.0 — Paridad con Warp (meses 5–8)

**Objetivo:** igualar las características distintivas de Warp, pero con la filosofía de brisa (ligero, local, rápido).

### Características
- [ ] **Bloques como unidades compartibles**: exportar un bloque (comando + salida + duración) a texto, Markdown o HTML. Copiar al portapapeles con un atajo.
- [ ] **Snippets / bloques guardados** ("Warp Drive" simplificado): guardar comandos frecuentes con nombre y tags (`brisa save deploy-prod`, `brisa run deploy-prod`). Sincronizados localmente en el archivo de config.
- [ ] **Command palette** (`Ctrl+Shift+P`): buscar y ejecutar acciones de brisa (limpiar bloques, cambiar tema, abrir config, buscar en historial, ejecutar snippet).
- [ ] **Búsqueda global de comandos** (`Ctrl+P`): buscar en historial + snippets + comandos del PATH y ejecutar directamente.
- [ ] **Agrupación por proyecto/sesión**: al abrir una carpeta, brisa recuerda los bloques recientes de esa carpeta y restaura el contexto.
- [ ] **Notificación visual de comando terminado**: si un comando tarda > N segundos, mostrar toast/notificación de Windows al finalizar.
- [ ] **Soporte multiplataforma real**: que la GUI funcione bien en Linux/macOS (no solo "compila"), con renderizado nativo básico o delegando al emulador de terminal del sistema.

### Criterio de "listo para la 2.0"
> Un usuario de Warp puede cambiar a brisa y no echar de menos ninguna característica esencial del flujo de trabajo diario.

---

## Fase 3.0 — Mejor que Warp (meses 9–14)

**Objetivo:** diferenciarse. Aquí brisa deja de ser "una alternativa ligera" y se convierte en "la terminal inteligente".

### Características (elegir según prioridad)
- [ ] **Asistente de comandos con IA local o remota**:
  - Explicar un error: `¿por qué falló?` → brisa interpreta el código de salida y sugiere cómo arreglarlo.
  - Traducir lenguaje natural a comando: `Listar los archivos grandes de esta carpeta` → `dir /a-d /s | sort ...`.
  - Sugerir el siguiente comando basado en el contexto (directorio, rama git, último comando).
  - *Nota:* esto requiere una dependencia opcional de red o un modelo pequeño. Se deja detrás de un feature flag para no romper la regla de cero dependencias del núcleo.
- [ ] **Detección automática de errores**: resaltar en rojo los bloques fallidos y ofrecer "reintentar con sudo/administrador" o "ver documentación" cuando sea relevante.
- [ ] **Grabación y reproducción de sesiones** (macros): grabar una secuencia de comandos y reproducirla (útil para setup de proyectos).
- [ ] **Workspaces**: abrir un proyecto y que brisa restaure directorio, variables de entorno, snippets y bloques abiertos.
- [ ] **Sincronización opcional de historial y snippets entre PCs**: cifrado de extremo a extremo, opt-in, autohospedado o mediante cuenta (más adelante).
- [ ] **Vista de comandos recientes en árbol**: ver qué comandos ejecuté después de `git checkout feature-x` (contexto de flujo).

### Criterio de "listo para la 3.0"
> Brisa no solo ejecuta comandos: ayuda a escribirlos, entender sus errores y reutilizarlos.

---

## Fase 4.0 — Ecosistema (meses 15+)

**Objetivo:** que brisa sea una plataforma, no solo una aplicación.

### Características
- [ ] **Sistema de plugins/extensiones**: Lua o Wasm (sandboxed) para añadir comandos internos, completers y temas sin recompilar brisa.
- [ ] **Integración con IDEs**: ser seleccionable como terminal integrado en Visual Studio Code, Visual Studio, etc.
- [ ] **Gestores de paquetes**: winget, Chocolatey, Scoop, Homebrew, apt para instalación y actualización (`brisa update`).
- [ ] **Brisa Server / remoto**: ejecutar brisa en una máquina y conectar desde otra (web o terminal), como SSH moderno pero con bloques.
- [ ] **Marketplace de snippets y temas**: compartir y descargar configuraciones de la comunidad.

---

## Roadmap resumido por trimestres

| Trimestre | Fase | Enfoque | Hito principal |
|-----------|------|---------|----------------|
| Q1 | 1.1 | Cimiento y pulido | Brisa es mi terminal principal sin bugs bloqueantes |
| Q2 | 1.1 → 1.2 | Pulido + productividad | Config TOML, alias, completado de argumentos |
| Q3 | 1.2 → 2.0 | Paridad Warp | Snippets, bloques compartibles, command palette |
| Q4 | 2.0 | Paridad multiplataforma | Funciona bien en Linux/macOS, búsqueda global |
| +Q1 | 3.0 | Inteligencia | Asistencia con IA, explicación de errores |
| +Q2 | 3.0 → 4.0 | Ecosistema | Plugins, workspaces, sincronización |

---

## Métricas de éxito por fase

| Fase | Métrica clave |
|------|---------------|
| 1.1 | 0 bugs críticos en 2 semanas de uso diario; arranque < 100 ms |
| 1.2 | Tiempo ahorrado por alias/completado medible (estimado > 20 % menos de pulsaciones) |
| 2.0 | Un ex-usuario de Warp puede reproducir su flujo de trabajo completo |
| 3.0 | Asistencia con IA reduce el tiempo de "¿por qué falló esto?" a < 30 s |
| 4.0 | Existen al menos 3 plugins de la comunidad y brisa está en winget/Scoop |

---

## Riesgos y mitigaciones

| Riesgo | Mitigación |
|--------|------------|
| **Quedarse solo en Windows** | Mantener `modo consola` funcional en Unix y priorizar GUI multiplataforma en la fase 2.0. |
| **Perder la ligereza al añadir dependencias** | Todo lo nuevo va detrás de feature flags (`serde`, `reqwest`, `wasmtime`, etc.). El binario base sigue siendo `std`-only. |
| **Quedarse atrás vs. el equipo de Warp** | No intentar clonar todo Warp. Elegir 2–3 características diferenciadoras (IA local, snippets offline, portabilidad) y hacerlas muy bien. |
| **Mantenimiento de FFI Win32** | Aislar todo el código `unsafe` en módulos `sys` y `gui` bien tipados; usar `brisa_check_win` para comprobar desde Linux. |

---

## Cómo usar este roadmap

1. Cada fase tiene una lista de issues con checkboxes. Cuando todos los checkboxes de una fase estén marcados, se lanza una versión estable (ej. `v1.1.0`, `v2.0.0`).
2. Antes de empezar una fase, elegir **máximo 3 features prioritarias** para no dispersarse.
3. Mantener un `CHANGELOG.md` actualizado con cada release.

---

> Brisa ya tiene la base más difícil: una terminal rápida, propia y con bloques. De aquí en adelante se trata de añadir valor paso a paso, sin prisa, pero sin parar.
