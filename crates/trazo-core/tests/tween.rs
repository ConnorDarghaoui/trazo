#![forbid(unsafe_code)]
//! @file tween.rs
//! @brief Extremos, orden y atomicidad de los intermedios.

use trazo_core::{
    AccionCapa, Deformacion, Dimensiones, Documento, Editor, Error, Interpolacion, Marca,
    SinCompresion, TipoDeformacion, Trayectoria,
};

fn inicial() -> Result<Deformacion, Error> {
    Deformacion::crear(
        Dimensiones::crear(200, 200)?,
        TipoDeformacion::Malla {
            columnas: 1,
            filas: 1,
            bicubica: false,
        },
    )
}

#[test]
fn evaluar_extremos_y_mitad() -> Result<(), Error> {
    let a = inicial()?;
    let b = a.mover(&[0, 1, 2, 3], [40, 0])?;
    for (curva, x) in [
        (Interpolacion::Lineal, 20),
        (Interpolacion::Suave, 20),
        (Interpolacion::CatmullRom, 20),
        (Interpolacion::Acelerar, 10),
        (Interpolacion::Frenar, 30),
        (Interpolacion::Bezier(0, 0), 5),
        (Interpolacion::Giro, 20),
    ] {
        assert_eq!(curva.pose(&a, &b, 0.)?, a);
        assert_eq!(curva.pose(&a, &b, 1.)?, b);
        assert_eq!(curva.pose(&a, &b, 0.5)?.cambios(), [[x, 0]; 4]);
        assert!(curva.evaluar(f64::NAN).is_err());
    }
    let giro = Deformacion::reconstruir(
        a.dimensiones(),
        a.tipo(),
        vec![[150, 50], [-50, 150], [50, -150], [-150, -50]],
    )?;
    assert_eq!(
        Interpolacion::Giro.pose(&a, &giro, 0.5)?.cambios()[0],
        [100, -6]
    );
    assert!(Interpolacion::Bezier(101, 0).evaluar(0.5).is_err());
    assert!(
        Interpolacion::Lineal
            .pose(
                &a,
                &Deformacion::crear(a.dimensiones(), TipoDeformacion::Curva { radio: 50 })?,
                0.5
            )
            .is_err()
    );
    Ok(())
}

#[test]
fn insertar_sin_reciclar_identidades() -> Result<(), Error> {
    let p = inicial()?;
    let doc = Documento::crear(p.dimensiones());
    let a = doc.primero();
    let mut e = Editor::crear(doc, SinCompresion, 1 << 20);
    e.cambiar_capa(a, AccionCapa::Deformar(Some(p.clone())))?;
    let otra = e.crear_pista(a)?;
    let b = e.duplicar_fotograma(a)?;
    e.cambiar_capa(b, AccionCapa::Deformar(Some(p.mover(&[0], [40, 0])?)))?;
    let antes = e.documento().capturar(24)?;
    assert!(
        e.interpolar(a, otra, 3, Interpolacion::Lineal, false)
            .is_err()
    );
    assert!(
        e.interpolar(a, b, usize::MAX, Interpolacion::Lineal, false)
            .is_err()
    );
    assert!(e.documento().coincide(&antes, 24));
    assert_eq!(e.interpolar(b, a, 3, Interpolacion::Lineal, false)?, a);
    let doc = e.documento();
    assert_eq!(doc.en_tiempo(1, 0), Some(otra));
    assert_eq!(doc.en_tiempo(0, 4), Some(b));
    assert_eq!(doc.posicion(b)?, 4);
    let medio = doc.en_tiempo(0, 2).ok_or(Error::FotogramaInexistente)?;
    assert_eq!(
        doc.capas(medio)?.activa().deformacion.as_ref(),
        Some(&p.mover(&[0], [20, 0])?)
    );
    let despues = doc.capturar(24)?;
    assert!(doc.coincide(&despues, 24));
    assert!(e.deshacer()?);
    assert!(e.documento().coincide(&antes, 24));
    assert!(e.rehacer()?);
    assert!(e.documento().coincide(&despues, 24));
    assert_eq!(e.documento().en_tiempo(0, 2), Some(medio));
    assert!(e.deshacer()?);
    e.interpolar(a, b, 3, Interpolacion::Suave, false)?;
    assert!(e.documento().capas(medio).is_err());
    assert!(!e.rehacer()?);
    let mut limitado = Editor::crear(Documento::desde_animacion(&antes), SinCompresion, 1);
    assert_eq!(
        limitado.interpolar(a, b, 3, Interpolacion::Lineal, false),
        Err(Error::PresupuestoInsuficiente)
    );
    assert!(limitado.documento().coincide(&antes, 24));
    Ok(())
}

#[test]
fn reemplazar_solo_poses_con_confirmacion() -> Result<(), Error> {
    let p = inicial()?;
    let doc = Documento::crear(p.dimensiones());
    let a = doc.primero();
    let mut e = Editor::crear(doc, SinCompresion, 1 << 20);
    let medio = e.duplicar_fotograma(a)?;
    e.trazar(medio, [(12, 13, [255; 4])])?;
    let b = e.duplicar_fotograma(a)?;
    for (id, x) in [(a, 0), (medio, 3), (b, 40)] {
        e.cambiar_capa(id, AccionCapa::Deformar(Some(p.mover(&[0], [x, 0])?)))?;
    }
    let antes = e.documento().capturar(24)?;
    assert_eq!(
        e.interpolar(a, b, 3, Interpolacion::Lineal, false),
        Err(Error::ConfirmacionNecesaria)
    );
    assert!(e.documento().coincide(&antes, 24));
    e.interpolar(a, b, 3, Interpolacion::Lineal, true)?;
    let capa = e.documento().capas(medio)?.activa();
    assert_eq!(capa.pixeles.leer_pixel(12, 13)?, [255; 4]);
    assert_eq!(capa.deformacion.as_ref(), Some(&p.mover(&[0], [20, 0])?));
    assert!(e.deshacer()?);
    assert!(e.documento().coincide(&antes, 24));
    Ok(())
}

#[test]
fn cancelar_lote_si_se_colapsa_una_pose() -> Result<(), Error> {
    let a = inicial()?;
    let b = Deformacion::reconstruir(
        a.dimensiones(),
        a.tipo(),
        vec![[200, 200], [-200, 200], [200, -200], [-200, -200]],
    )?;
    let doc = Documento::crear(a.dimensiones());
    let inicio = doc.primero();
    let mut e = Editor::crear(doc, SinCompresion, 1 << 20);
    e.cambiar_capa(inicio, AccionCapa::Deformar(Some(a)))?;
    let fin = e.duplicar_fotograma(inicio)?;
    e.cambiar_capa(fin, AccionCapa::Deformar(Some(b)))?;
    let antes = e.documento().capturar(24)?;
    let bytes = e.memoria_bytes();
    assert_eq!(
        e.interpolar(inicio, fin, 3, Interpolacion::Lineal, false),
        Err(Error::PosesIncompatibles)
    );
    assert!(e.documento().coincide(&antes, 24));
    assert_eq!(e.memoria_bytes(), bytes);
    Ok(())
}

#[test]
fn giro_no_desvia_el_nodo_central_en_curva_y_malla_par() -> Result<(), Error> {
    let dim = Dimensiones::crear(512, 320)?;
    let curva_a = Deformacion::crear(dim, TipoDeformacion::Curva { radio: 100 })?;
    let curva_b = curva_a.mover(&[1], [0, 30])?;
    let medio_curva = Interpolacion::Giro.pose(&curva_a, &curva_b, 0.5)?;
    assert_eq!(medio_curva.cambios()[1], [0, 15]);
    let inverso_curva = Interpolacion::Giro.pose(&curva_b, &curva_a, 0.5)?;
    assert_eq!(inverso_curva.cambios()[1], [0, 15]);

    let malla_a = Deformacion::crear(
        dim,
        TipoDeformacion::Malla {
            columnas: 2,
            filas: 2,
            bicubica: false,
        },
    )?;
    let malla_b = malla_a.mover(&[4], [0, 40])?;
    let medio_malla = Interpolacion::Giro.pose(&malla_a, &malla_b, 0.5)?;
    assert_eq!(medio_malla.cambios()[4], [0, 20]);
    Ok(())
}

#[test]
fn rechazar_extremos_incompatibles_antes_de_pedir_confirmacion() -> Result<(), Error> {
    let p = inicial()?;
    let curva = Deformacion::crear(p.dimensiones(), TipoDeformacion::Curva { radio: 50 })?;
    let doc = Documento::crear(p.dimensiones());
    let a = doc.primero();
    let mut e = Editor::crear(doc, SinCompresion, 1 << 20);
    let medio = e.duplicar_fotograma(a)?;
    let b = e.duplicar_fotograma(a)?;
    e.cambiar_capa(a, AccionCapa::Deformar(Some(p.clone())))?;
    e.cambiar_capa(medio, AccionCapa::Deformar(Some(p.mover(&[0], [5, 0])?)))?;
    e.cambiar_capa(b, AccionCapa::Deformar(Some(curva)))?;
    assert_eq!(
        e.interpolar(a, b, 3, Interpolacion::Lineal, false),
        Err(Error::PosesIncompatibles)
    );
    Ok(())
}

#[test]
fn procrustes_preserva_area_y_simetria_en_rotacion_pura() -> Result<(), Error> {
    let dim = Dimensiones::crear(200, 200)?;
    let a = Deformacion::crear(
        dim,
        TipoDeformacion::Malla {
            columnas: 1,
            filas: 1,
            bicubica: false,
        },
    )?;
    // Rotación rígida pura de +90° alrededor de (100, 100):
    // [0,0]->[200,0], [200,0]->[200,200], [0,200]->[0,0], [200,200]->[0,200].
    let b = Deformacion::reconstruir(
        dim,
        a.tipo(),
        vec![[200, 0], [0, 200], [0, -200], [-200, 0]],
    )?;
    let area = |pose: &Deformacion| -> f64 {
        let n: Vec<[f32; 2]> = pose.nodos().collect();
        // Cuadrilátero (n0, n1, n3, n2): área por producto cruzado de diagonales.
        let d1 = [f64::from(n[3][0] - n[0][0]), f64::from(n[3][1] - n[0][1])];
        let d2 = [f64::from(n[2][0] - n[1][0]), f64::from(n[2][1] - n[1][1])];
        0.5 * (d1[0] * d2[1] - d1[1] * d2[0]).abs()
    };
    for t in [0.1, 0.25, 0.5, 0.75, 0.9] {
        let p =
            Interpolacion::Lineal.pose_con_trayectoria(&a, &b, t, Trayectoria::Giro, None, None)?;
        let inv = Interpolacion::Lineal.pose_con_trayectoria(
            &b,
            &a,
            1.0 - t,
            Trayectoria::Giro,
            None,
            None,
        )?;
        assert_eq!(p, inv);
        // La interpolación lineal colapsaría el área a 20_000 en t = 0.5; Procrustes conserva ~40_000.
        assert!((area(&p) - 40_000.0).abs() < 400.0);
    }
    // Giro combinado con curva temporal (Acelerar(0.5) == 0.25).
    let giro_acelerado =
        Interpolacion::Acelerar.pose_con_trayectoria(&a, &b, 0.5, Trayectoria::Giro, None, None)?;
    let giro_cuarto =
        Interpolacion::Lineal.pose_con_trayectoria(&a, &b, 0.25, Trayectoria::Giro, None, None)?;
    assert_eq!(giro_acelerado, giro_cuarto);
    Ok(())
}

#[test]
fn catmull_rom_centripeto_usa_vecinos_y_es_simetrico() -> Result<(), Error> {
    let dim = Dimensiones::crear(512, 320)?;
    let base = Deformacion::crear(dim, TipoDeformacion::Curva { radio: 100 })?;
    let p0 = base.clone();
    let p1 = base.mover(&[1], [0, 20])?;
    let p2 = base.mover(&[1], [20, 20])?;
    let p3 = base.mover(&[1], [20, 0])?;

    // Sin vecinos: reflexión lineal natural => trayectoria recta en el punto medio.
    let sin_vecinos = Interpolacion::Lineal.pose_con_trayectoria(
        &p1,
        &p2,
        0.5,
        Trayectoria::CatmullRom,
        None,
        None,
    )?;
    assert_eq!(sin_vecinos.cambios()[1], [10, 20]);

    // Con vecinos (arco U invertido): el punto medio se arquea suavemente por encima de y = 20.
    let con_vecinos = Interpolacion::Lineal.pose_con_trayectoria(
        &p1,
        &p2,
        0.5,
        Trayectoria::CatmullRom,
        Some(&p0),
        Some(&p3),
    )?;
    assert_eq!(con_vecinos.cambios()[1][0], 10);
    assert!(con_vecinos.cambios()[1][1] > 20);

    // Simetría exacta al invertir tramo y vecinos.
    let directo = Interpolacion::Lineal.pose_con_trayectoria(
        &p1,
        &p2,
        0.25,
        Trayectoria::CatmullRom,
        Some(&p0),
        Some(&p3),
    )?;
    let inverso = Interpolacion::Lineal.pose_con_trayectoria(
        &p2,
        &p1,
        0.75,
        Trayectoria::CatmullRom,
        Some(&p3),
        Some(&p0),
    )?;
    assert_eq!(directo, inverso);

    // Integración completa en documento con 4 fotogramas clave.
    let doc = Documento::crear(dim);
    let f0 = doc.primero();
    let mut e = Editor::crear(doc, SinCompresion, 1 << 20);
    let f1 = e.duplicar_fotograma(f0)?;
    let f2 = e.duplicar_fotograma(f0)?;
    let f3 = e.duplicar_fotograma(f0)?;
    for (id, pose) in [(f0, &p0), (f1, &p1), (f2, &p2), (f3, &p3)] {
        e.cambiar_capa(id, AccionCapa::Deformar(Some(pose.clone())))?;
    }
    e.interpolar_con_trayectoria(
        f1,
        f2,
        1,
        Interpolacion::Lineal,
        Trayectoria::CatmullRom,
        false,
    )?;
    let medio = e
        .documento()
        .en_tiempo(0, 2)
        .ok_or(Error::FotogramaInexistente)?;
    assert_eq!(
        e.documento().capas(medio)?.activa().deformacion.as_ref(),
        Some(&con_vecinos)
    );
    Ok(())
}

#[test]
fn intermedios_existentes_respetan_espacio_temporal() -> Result<(), Error> {
    let p = inicial()?;
    let doc = Documento::crear(p.dimensiones());
    let f0 = doc.primero();
    let mut e = Editor::crear(doc, SinCompresion, 1 << 20);
    let f1 = e.duplicar_fotograma(f0)?;
    let f2 = e.duplicar_fotograma(f0)?;
    // F0 en t=0, F1 en t=1 (con espacio=2 => F2 queda en t=4).
    e.cambiar_marca(
        f1,
        Marca {
            espacio: 2,
            ..Marca::default()
        },
    )?;
    e.cambiar_capa(f0, AccionCapa::Deformar(Some(p.clone())))?;
    e.cambiar_capa(f1, AccionCapa::Deformar(Some(p.clone())))?;
    e.cambiar_capa(f2, AccionCapa::Deformar(Some(p.mover(&[0], [40, 0])?)))?;
    assert_eq!(e.documento().posicion(f0)?, 0);
    assert_eq!(e.documento().posicion(f1)?, 1);
    assert_eq!(e.documento().posicion(f2)?, 4);
    e.interpolar(f0, f2, 1, Interpolacion::Lineal, true)?;
    // t = (1 - 0) / (4 - 0) = 0.25 => desplazamiento [10, 0], no [20, 0].
    assert_eq!(
        e.documento().capas(f1)?.activa().deformacion.as_ref(),
        Some(&p.mover(&[0], [10, 0])?)
    );
    Ok(())
}

#[test]
fn insertar_y_recalcular_respetan_el_mismo_tiempo() -> Result<(), Error> {
    let p = inicial()?;
    let doc = Documento::crear(p.dimensiones());
    let a = doc.primero();
    let mut e = Editor::crear(doc, SinCompresion, 1 << 20);
    e.cambiar_capa(a, AccionCapa::Deformar(Some(p.clone())))?;
    e.cambiar_marca(
        a,
        Marca {
            espacio: 2,
            ..Marca::default()
        },
    )?;
    let b = e.duplicar_fotograma(a)?;
    e.cambiar_capa(b, AccionCapa::Deformar(Some(p.mover(&[0], [40, 0])?)))?;
    e.interpolar(a, b, 1, Interpolacion::Lineal, true)?;
    let doc = e.documento();
    let medio = doc.en_tiempo(0, 3).ok_or(Error::FotogramaInexistente)?;
    assert_eq!(doc.posicion(b)?, 4);
    assert_eq!(
        doc.capas(medio)?.activa().deformacion.as_ref(),
        Some(&p.mover(&[0], [30, 0])?)
    );
    let antes = doc.capturar(24)?;
    e.interpolar(b, a, 1, Interpolacion::Lineal, true)?;
    assert!(e.documento().coincide(&antes, 24));
    Ok(())
}

#[test]
fn rechazar_extremos_caducados_al_buscar_vecinos() -> Result<(), Error> {
    let p = inicial()?;
    let tipo = p.tipo();
    let doc = Documento::crear(p.dimensiones());
    let a = doc.primero();
    let id = doc.capas(a)?.activa().id;
    let mut e = Editor::crear(doc, SinCompresion, 1 << 20);
    e.cambiar_capa(a, AccionCapa::Deformar(Some(p)))?;
    let b = e.duplicar_fotograma(a)?;
    let antiguo = e.duplicar_fotograma(b)?;
    e.deshacer()?;
    let nuevo = e.duplicar_fotograma(b)?;
    let fin = e.duplicar_fotograma(nuevo)?;
    let doc = e.documento();
    assert!(doc.capas(antiguo).is_err());
    assert!(doc.poses_vecinas(nuevo, fin, id, tipo).0.is_some());
    assert_eq!(doc.poses_vecinas(antiguo, fin, id, tipo), (None, None));
    assert_eq!(doc.poses_vecinas(b, antiguo, id, tipo), (None, None));
    Ok(())
}

#[test]
fn trasladar_en_recta_y_semicirculo_sin_deformar_la_capa() -> Result<(), Error> {
    let d = Dimensiones::crear(64, 64)?;
    let a = Deformacion::crear(
        d,
        TipoDeformacion::Malla {
            columnas: 1,
            filas: 1,
            bicubica: false,
        },
    )?;
    let b = a.mover(&[0, 1, 2, 3], [20, 0])?;
    let pose = |s, tray| Interpolacion::Lineal.pose_con_trayectoria(&a, &b, s, tray, None, None);
    assert_eq!(pose(0.5, Trayectoria::Lineal)?.cambios(), &[[10, 0]; 4]);
    assert_eq!(
        pose(0.5, Trayectoria::Circular(180))?.cambios(),
        &[[10, -10]; 4]
    );
    assert_eq!(
        pose(0.5, Trayectoria::Circular(-180))?.cambios(),
        &[[10, 10]; 4]
    );
    assert_eq!(
        pose(0.5, Trayectoria::Circular(0))?.cambios(),
        &[[10, 0]; 4]
    );
    assert!(pose(0., Trayectoria::Circular(180))? == a);
    assert!(pose(1., Trayectoria::Circular(180))? == b);
    assert!(pose(0., Trayectoria::Circular(271)).is_err());
    for i in 1..20 {
        let p = pose(f64::from(i) / 20., Trayectoria::Circular(180))?;
        let [x, y] = p.cambios()[0];
        let radio = f64::from(x - 10).hypot(f64::from(y));
        assert!((radio - 10.).abs() <= 2.0f64.sqrt() / 2.);
        assert!(p.cambios().iter().all(|&n| n == [x, y]));
    }
    let p = Interpolacion::Acelerar.pose_con_trayectoria(
        &a,
        &b,
        0.5,
        Trayectoria::Circular(180),
        None,
        None,
    )?;
    assert!(p == pose(0.25, Trayectoria::Circular(180))?);
    Ok(())
}

#[test]
fn cerrar_vuelta_sin_girar_la_capa() -> Result<(), Error> {
    let d = Dimensiones::crear(128, 128)?;
    let base = Deformacion::crear(
        d,
        TipoDeformacion::Malla {
            columnas: 1,
            filas: 1,
            bicubica: false,
        },
    )?;
    let curva = Interpolacion::Lineal;
    let pose = |t| curva.pose_con_trayectoria(&base, &base, t, Trayectoria::Vuelta(12), None, None);
    for (t, delta) in [
        (0., [0, 0]),
        (0.25, [12, 12]),
        (0.5, [24, 0]),
        (0.75, [12, -12]),
        (1., [0, 0]),
    ] {
        assert_eq!(pose(t)?.cambios(), &[delta; 4]);
    }
    Ok(())
}

#[test]
fn recorrer_cuadro_a_velocidad_constante_y_cerrar() -> Result<(), Error> {
    use trazo_core::{Camino, Movimiento};
    let m = Movimiento::crear(0, 12, Camino::Cuadro([-8, 4]), Interpolacion::Lineal)?;
    for (t, esperado) in [
        (0, [0, 0]),
        (1, [-2, 0]),
        (4, [-8, 0]),
        (5, [-8, 2]),
        (6, [-8, 4]),
        (7, [-6, 4]),
        (10, [0, 4]),
        (11, [0, 2]),
        (12, [0, 0]),
    ] {
        assert_eq!(m.desplazamiento(t), Some(esperado));
    }
    assert_eq!(m.desplazamiento(13), None);
    assert!(Movimiento::crear(0, 12, Camino::Cuadro([0, 4]), Interpolacion::Lineal).is_err());
    Ok(())
}

#[test]
fn contrastar_camino_libre_con_busqueda_lineal() -> Result<(), Error> {
    use trazo_core::{Camino, MAX_VERTICES_CAMINO, Movimiento, RutaLibre};
    let puntos: Vec<_> = (0..MAX_VERTICES_CAMINO)
        .map(|i| [i as i16 * 10, ((i * 13) % 41) as i16])
        .collect();
    let ruta = RutaLibre::crear(&puntos)?;
    let m = Movimiento::crear(0, 1439, Camino::Libre(ruta), Interpolacion::Lineal)?;
    let longitudes: Vec<_> = puntos
        .windows(2)
        .map(|p| {
            let [a, b] = [p[0], p[1]];
            f64::from(b[0] - a[0]).hypot(f64::from(b[1] - a[1]))
        })
        .collect();
    let total: f64 = longitudes.iter().sum();
    for t in 0..1440 {
        let mut restante = total * f64::from(t) / 1439.;
        let mut esperado = puntos[MAX_VERTICES_CAMINO - 1].map(i32::from);
        for (par, &largo) in puntos.windows(2).zip(&longitudes) {
            if restante <= largo {
                esperado = std::array::from_fn(|i| {
                    (f64::from(par[0][i]) + f64::from(par[1][i] - par[0][i]) * restante / largo)
                        .round() as i32
                });
                break;
            }
            restante -= largo;
        }
        let actual = m.desplazamiento(t).ok_or(Error::DatosInvalidos)?;
        assert!(
            actual
                .iter()
                .zip(esperado)
                .all(|(&a, b)| a.abs_diff(b) <= 1)
        );
    }
    assert_eq!(m.desplazamiento(0), Some([0, 0]));
    assert_eq!(
        m.desplazamiento(1439),
        puntos.last().map(|p| p.map(i32::from))
    );
    assert_eq!(m.desplazamiento(1440), None);
    assert!(RutaLibre::crear(&[[1, 0], [3, 0]]).is_err());
    assert!(RutaLibre::crear(&[[0, 0], [0, 0]]).is_err());
    assert!(RutaLibre::crear(&[[0, 0]; MAX_VERTICES_CAMINO + 1]).is_err());
    Ok(())
}
